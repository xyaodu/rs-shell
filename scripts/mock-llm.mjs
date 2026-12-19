// Minimal OpenAI-compatible mock server for exercising the native Rust agent
// loop (model SSE stream -> tool call -> UI approval -> tool result -> final
// answer) without any API key. Node.js is only needed for this optional test
// helper; rs-shell itself does not depend on Node.
//
// Usage:  node scripts/mock-llm.mjs [port]        (default 11434)
// Settings: Base URL http://127.0.0.1:11434/v1, model mock-agent, API key empty.
//
// Behaviour: on the first call for a user message, it asks for
// terminal_execute with the first `backticked` command in the prompt (or
// `echo mock-agent-ok`). On the follow-up call it streams a summary that
// includes the tool result text.

import http from "node:http";

const port = Number(process.argv[2] || 11434);

function chunk(model, delta, finish = null) {
  return {
    id: "chatcmpl-mock",
    object: "chat.completion.chunk",
    created: 1,
    model,
    choices: [{ index: 0, delta, finish_reason: finish }],
  };
}

const server = http.createServer(async (req, res) => {
  if (req.method === "POST" && req.url.endsWith("/chat/completions")) {
    let raw = "";
    for await (const part of req) raw += part;
    let body = {};
    try {
      body = JSON.parse(raw);
    } catch {}
    const model = body.model || "mock-agent";
    const messages = body.messages || [];
    const toolResults = messages.filter((m) => m.role === "tool");
    const lastUser = [...messages].reverse().find((m) => m.role === "user");
    const userText = typeof lastUser?.content === "string" ? lastUser.content : JSON.stringify(lastUser?.content || "");
    const matches = [...userText.matchAll(/`([^`]+)`/g)].map((m) => m[1]);
    const command = matches[0] || "echo mock-agent-ok";

    const chunks = [];
    if (toolResults.length === 0) {
      chunks.push(chunk(model, { role: "assistant", content: `我来执行命令：\n\`\`\`bash\n${command}\n\`\`\`\n` }));
      chunks.push(
        chunk(model, {
          tool_calls: [{ index: 0, id: "call_mock_1", type: "function", function: { name: "terminal_execute", arguments: "" } }],
        }),
      );
      chunks.push(
        chunk(model, {
          tool_calls: [
            { index: 0, function: { arguments: JSON.stringify({ command, reason: "mock 模型测试执行与审批流程" }) } },
          ],
        }),
      );
      chunks.push(chunk(model, {}, "tool_calls"));
    } else {
      const last = toolResults[toolResults.length - 1];
      const text = Array.isArray(last.content)
        ? last.content.map((c) => c.text || "").join("")
        : String(last.content || "");
      const preview = text.slice(0, 1500) || "(无输出)";
      chunks.push(chunk(model, { role: "assistant", content: "执行结束，工具返回如下：\n\n" }));
      chunks.push(chunk(model, { content: "```\n" + preview + "\n```\n" }));
      chunks.push(chunk(model, {}, "stop"));
    }
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    for (const c of chunks) res.write(`data: ${JSON.stringify(c)}\n\n`);
    res.write("data: [DONE]\n\n");
    res.end();
    return;
  }
  res.writeHead(404, { "content-type": "application/json" });
  res.end(JSON.stringify({ error: "not found; POST /v1/chat/completions" }));
});

server.listen(port, "127.0.0.1", () => {
  console.log(`mock OpenAI-compatible server: http://127.0.0.1:${port}/v1 (model: mock-agent)`);
});
