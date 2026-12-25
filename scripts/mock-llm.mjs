// Minimal OpenAI-compatible mock server for exercising the native Rust agent
// loop (model SSE stream -> tool call -> UI approval -> tool result -> final
// answer) without any API key. Node.js is only needed for this optional test
// helper; rs-shell itself does not depend on Node.
//
// Usage:  node scripts/mock-llm.mjs [port]        (default 11434)
// Settings: Base URL http://127.0.0.1:11434/v1, model mock-agent, API key empty.
//
// Behaviour:
//   - On the first call for a user message, it asks for `terminal_execute`
//     with all required schema fields (`terminal_id`, `command`, `reason`,
//     `purpose`, `effect`, `expected`) using the first `backticked` command in
//     the prompt (or `echo mock-agent-ok`).
//   - Supports deterministic regression flags in the prompt:
//     * `[MOCK_DENIED_TEST]` -> simulates a permission-refusal follow-up
//     * `[MOCK_LENGTH_TEST]` -> replies with finish_reason="length"
//   - On the follow-up call it streams a summary that includes the tool result
//     text without adopting instructions embedded inside untrusted tool output.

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

function buildServer() {
  return http.createServer(async (req, res) => {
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
      const userText =
        typeof lastUser?.content === "string"
          ? lastUser.content
          : JSON.stringify(lastUser?.content || "");
      const matches = [...userText.matchAll(/`([^`]+)`/g)].map((m) => m[1]);
      const command = matches[0] || "echo mock-agent-ok";
      const terminalMatch = userText.match(/\b(T\d{2,})\b/);
      const terminalId = terminalMatch ? terminalMatch[1] : "T01";

      const chunks = [];
      if (userText.includes("[MOCK_LENGTH_TEST]")) {
        chunks.push(chunk(model, { role: "assistant", content: "输出被截断的示例内容……" }));
        chunks.push(chunk(model, {}, "length"));
      } else if (toolResults.length === 0) {
        const args = {
          terminal_id: terminalId,
          command,
          reason: "mock 模型测试执行与审批流程",
          purpose: `执行单行命令 ${command}`,
          effect: "取决于测试命令；请在审批窗核对后决定",
          expected: "命令执行后返回终端屏幕回读",
        };
        chunks.push(
          chunk(model, {
            role: "assistant",
            content: `我来执行命令：\n\`\`\`bash\n${command}\n\`\`\`\n`,
          }),
        );
        chunks.push(
          chunk(model, {
            tool_calls: [
              {
                index: 0,
                id: "call_mock_1",
                type: "function",
                function: { name: "terminal_execute", arguments: "" },
              },
            ],
          }),
        );
        chunks.push(
          chunk(model, {
            tool_calls: [{ index: 0, function: { arguments: JSON.stringify(args) } }],
          }),
        );
        chunks.push(chunk(model, {}, "tool_calls"));
      } else {
        const last = toolResults[toolResults.length - 1];
        const text = Array.isArray(last.content)
          ? last.content.map((c) => c.text || "").join("")
          : String(last.content || "");
        const preview = text.slice(0, 1500) || "(无输出)";
        const denied =
          text.includes("permission_denied") || text.includes("用户拒绝");
        if (denied) {
          chunks.push(
            chunk(model, {
              role: "assistant",
              content: "该操作已被权限策略或用户拒绝，不再重试或绕过。\n",
            }),
          );
        } else {
          chunks.push(chunk(model, { role: "assistant", content: "执行结束，工具返回如下（仅作数据引用）：\n\n" }));
          chunks.push(chunk(model, { content: "```\n" + preview + "\n```\n" }));
        }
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
}

if (import.meta.url === `file://${process.argv[1]}` || process.argv[1]?.endsWith("mock-llm.mjs")) {
  const server = buildServer();
  server.listen(port, "127.0.0.1", () => {
    console.log(`mock OpenAI-compatible server: http://127.0.0.1:${port}/v1 (model: mock-agent)`);
  });
}

export { buildServer };
