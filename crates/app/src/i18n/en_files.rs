//! English dictionary for the file / SFTP / knowledge-base screens, plus the
//! server monitor, approval log, local credential and backdrop surfaces.
//!
//! Populated by the files/knowledge i18n contributor. Keep `lookup` infallible.
//! Keys are the exact Chinese source strings; dynamic messages (counts, paths,
//! errors) are composed in the UI modules and are not listed here.

/// Look up the English rendering for a Chinese source string, or `None` when
/// no entry is registered yet.
pub fn lookup(zh: &str) -> Option<&'static str> {
    Some(match zh {
        "独立文件页" => "Standalone page",
        "终端下方" => "Below terminal",
        "显示" => "Display",
        // ------------------------------------------------------------------
        // SFTP file panel: toolbar, tree, context menus, footer and hints.
        // ------------------------------------------------------------------
        "SFTP 连接已断开，操作未完成" => "SFTP connection lost; the operation was not completed",
        "SFTP 未连接，无法打开文件" => "SFTP is not connected; cannot open the file",
        "SFTP 未连接，无法上传" => "SFTP is not connected; cannot upload",
        "SFTP 正在连接，请稍后重试" => "SFTP is connecting; try again shortly",
        "SFTP 未连接" => "SFTP is not connected",
        "暂不支持递归下载目录" => "Recursive folder downloads are not supported yet",
        "名称不能为空，也不能包含路径分隔符" => {
            "The name cannot be empty or contain path separators"
        }
        "未识别到本地文件路径" => "No local file path was recognized",
        "根目录 /" => "Root /",
        "新建文件夹" => "New folder",
        "重命名" => "Rename",
        "复制远端路径" => "Copy remote path",
        "打开下载文件夹" => "Open downloads folder",
        "下载" => "Download",
        "下载选中文件到默认下载文件夹" => {
            "Download the selected file to the default downloads folder"
        }
        "上传" => "Upload",
        "把文件上传到当前目录 · 也可以直接拖入文件" => {
            "Upload files to the current folder · You can also drop files here"
        }
        "选择要上传的文件" => "Choose files to upload",
        "已复制远端路径" => "Remote path copied",
        "文件夹" => "Folder",
        "在根目录新建文件夹" => "New folder in root",
        "设为上传目标" => "Set as upload target",
        "SFTP 正在连接或尚未就绪…" => "SFTP is connecting or not ready yet…",
        "请先连接 SFTP 并等待目录加载完成" => {
            "Connect SFTP and wait for the directory to finish loading"
        }
        "请先选择一个要下载的文件" => "Select a file to download first",
        "正在读取…" => "Loading…",
        "展开 / 收起" => "Expand / collapse",
        "打开（查看 / 编辑）" => "Open (view / edit)",
        "下载到默认文件夹" => "Download to default folder",
        "双击文件可预览或编辑；拖入文件可上传到当前目录。" => {
            "Double-click a file to preview or edit it; drop files here to upload to the current folder."
        }
        "清除已完成" => "Clear completed",
        "确认删除" => "Confirm delete",
        // Editor modal.
        "编辑远端文件" => "Edit remote file",
        "正在读取远端文件…" => "Reading remote file…",
        "正在写回服务器…" => "Writing back to the server…",
        "● 有未保存的修改" => "● Unsaved changes",
        "已保存并生效" => "Saved and applied",
        "未修改" => "Unchanged",
        "正在从服务器读取文件…" => "Reading file from the server…",
        "文件暂未加载，可点击「重新读取」重试。" => {
            "The file is not loaded yet; click Reload to try again."
        }
        "SFTP 已断开，无法读取或保存该文件。" => {
            "SFTP is disconnected; this file cannot be read or saved."
        }
        "有未保存的修改。放弃后这些修改不会写入服务器。" => {
            "You have unsaved changes. Discarding them will not write them to the server."
        }
        "放弃修改并关闭" => "Discard changes and close",
        "继续编辑" => "Keep editing",
        "Ctrl+S 保存；保存后会写回服务器并读回校验。" => {
            "Ctrl+S to save; saving writes back to the server and verifies the read-back."
        }
        "保存并写回服务器" => "Save and write back",
        "重新读取" => "Reload",
        "SFTP 连接已断开，无法写入远端文件" => {
            "SFTP connection lost; cannot write to the remote file"
        }
        "SFTP 连接已断开，无法重新读取" => "SFTP connection lost; cannot reload",
        // File types, table headers and transfer states.
        "符号链接" => "Symlink",
        "文本" => "Text",
        "日志" => "Log",
        "配置" => "Config",
        "图片" => "Image",
        "压缩包" => "Archive",
        "文档" => "Document",
        "表格" => "Spreadsheet",
        "演示文稿" => "Presentation",
        "文件" => "File",
        "未知" => "Unknown",
        "大小" => "Size",
        "类型" => "Type",
        "权限" => "Permissions",
        "修改时间" => "Modified",
        "完成" => "Done",
        "失败" => "Failed",
        "暂停" => "Pause",
        "继续" => "Resume",
        "已暂停" => "Paused",

        // ------------------------------------------------------------------
        // Server monitor panel.
        // ------------------------------------------------------------------
        "连接后可查看 CPU / 内存 / 磁盘 / 网络监控。" => {
            "Connect to view CPU / memory / disk / network monitoring."
        }
        "采样只读取系统状态，不会修改服务器。" => {
            "Sampling only reads system state and does not modify the server."
        }
        "正在采集第一帧…" => "Collecting the first sample…",
        "CPU 与网络速率根据相邻两次采样计算，首次采样仅用于建立基准。" => {
            "CPU and network rates are computed from two consecutive samples; the first sample only establishes a baseline."
        }
        "服务器监控" => "Server monitor",
        "隐藏" => "Hide",
        "立即刷新" => "Refresh now",
        "自动 (2 s)" => "Auto (2 s)",
        "等待首次采样" => "Waiting for first sample",
        "内存" => "Memory",
        "磁盘" => "Disk",
        "网络" => "Network",
        "非 lo" => "Non-lo",
        "缓慢上升" => "Rising slowly",
        "缓慢下降" => "Falling slowly",
        "基本平稳" => "Mostly stable",
        "采样中" => "Sampling",
        "内存 %" => "Memory %",
        "本次采样输出" => "Current sample output",
        "合并单次 exec · 只读" => "Single combined exec · read-only",
        "解析口径" => "Parsing rules",
        "差值 · 不落盘" => "Deltas · not persisted",
        "stat 相邻采样差值" => "Delta between adjacent stat samples",
        "df -P 的根分区 /" => "Root partition / from df -P",
        "非 lo 接口 rx / tx 差值" => "Non-lo interface rx / tx delta",
        "负载" => "Load",
        "首帧" => "First sample",
        "无速率，显示 —" => "No rate yet; shown as —",
        "缓存" => "Cache",
        "内存 90 点，不写磁盘" => "90 memory points; never written to disk",
        "最近采样" => "Recent samples",
        "每 2 秒刷新 · 仅当前终端" => "Refreshes every 2 s · current terminal only",
        "时间" => "Time",
        "网络 入" => "Net in",
        "网络 出" => "Net out",
        "负载 1m" => "Load 1m",
        "暂无采样记录" => "No samples yet",
        "网络 B/s" => "Network B/s",
        "↑ 出" => "↑ Out",
        "↓ 入" => "↓ In",
        "运行时间" => "Uptime",
        "数据源" => "Data source",
        "/proc · 只读" => "/proc · read-only",
        "采样" => "Sampling",
        "2 s · 差值计算" => "2 s · delta calculation",
        "采样探针" => "Sample probes",
        "速率按两次采样计算 · 不统计回环接口 · 仅支持 Linux" => {
            "Rates use two consecutive samples · loopback excluded · Linux only"
        }

        // ------------------------------------------------------------------
        // Approval log: record kinds, status labels and status explanations.
        // ------------------------------------------------------------------
        "执行命令" => "Execute command",
        "写入输入行" => "Type input line",
        "本机命令" => "Local command",
        "写入本机文件" => "Write local file",
        "等待你的决定" => "Waiting for your decision",
        "已批准" => "Approved",
        "已拒绝" => "Denied",
        "已取消" => "Cancelled",
        "执行中 · 等待回显" => "Running · waiting for echo",
        "已回读 · 回显稳定" => "Read back · echo stable",
        "回读失败 / 执行失败" => "Read-back failed / execution failed",
        "等待回显超时" => "Timed out waiting for echo",
        "等待你在审批窗口做出决定。" => "Waiting for your decision in the approval window.",
        "已通过审批（写入输入行类请求需用户再按回车才会执行）。" => {
            "Approved (requests that only write to the input line still need you to press Enter before they run)."
        }
        "未获批准，没有执行。" => "Not approved; nothing was executed.",
        "审批/执行被取消，没有确认执行。" => {
            "The approval/execution was cancelled; execution was not confirmed."
        }
        "已获批准，命令已填入左侧终端并回车，正在等待回显/提示符。" => {
            "Approved; the command was typed into the left terminal and Enter was pressed. Waiting for echo/prompt."
        }
        "已把命令填入终端；检测到回显变化并回到提示符、屏幕稳定。" => {
            "The command was typed into the terminal; echo changed, the prompt returned, and the screen is stable."
        }
        "命令已请求执行，但终端断开、标签关闭或发送失败，未确认执行结果。" => {
            "Execution was requested, but the terminal disconnected, the tab closed, or sending failed; the result was not confirmed."
        }
        "已填入终端，但 125 秒内未确认回到提示符；可能仍在运行或等待输入。" => {
            "The command was typed into the terminal, but a return to the prompt was not confirmed within 125 seconds; it may still be running or waiting for input."
        }

        // ------------------------------------------------------------------
        // Local credential vault and background image errors.
        // ------------------------------------------------------------------
        "加密凭据格式无效" => "Invalid encrypted credential format",
        "不支持的加密凭据格式" => "Unsupported encrypted credential format",
        "加密凭据解密后不是有效文本" => "Decrypted credential is not valid text",
        "背景图尺寸为 0" => "Background image has zero size",

        "未上传：暂不支持上传文件夹。" => "Not uploaded: folder upload is not supported yet.",
        "（仅空目录）" => "(empty folders only)",
        "文件超过 512 KiB，暂不支持在文本编辑器中打开" => "File exceeds 512 KiB and cannot be opened in the text editor yet",
        "这看起来是二进制文件，不能作为文本编辑" => "This looks like a binary file and cannot be edited as text",
        "文件不是有效的 UTF-8 文本，不能作为文本编辑" => "File is not valid UTF-8 text and cannot be edited as text",
        "待保存内容过大，已拒绝写入" => "Content to save is too large; write refused",
        "保存后读回的内容与编辑器不一致，文件可能未生效" => "Read-back after saving differs from the editor; the file may not have been updated",
        "无法读取远端文件信息：" => "Cannot read remote file info: ",
        "无法读取远端文件：" => "Cannot read remote file: ",
        "读取远端文件中途失败：" => "Failed while reading the remote file: ",
        "无法打开远端文件用于写入：" => "Cannot open the remote file for writing: ",
        "写入远端文件失败：" => "Failed to write the remote file: ",
        "刷新远端文件失败：" => "Failed to refresh the remote file: ",
        "保存后无法重新打开文件验证：" => "Cannot reopen the file after saving to verify it: ",
        "保存后读回失败：" => "Read-back after saving failed: ",
        "SFTP 不可用：" => "SFTP unavailable: ",
        "已创建目录 " => "Created folder ",
        "已删除文件 " => "Deleted file ",
        "已删除目录 " => "Deleted folder ",
        "已重命名 " => "Renamed ",
        "已下载 " => "Downloaded ",
        "已上传 " => "Uploaded ",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_sftp_monitor_approval_and_error_terms() {
        assert_eq!(lookup("服务器监控"), Some("Server monitor"));
        assert_eq!(lookup("根目录 /"), Some("Root /"));
        assert_eq!(lookup("重命名"), Some("Rename"));
        assert_eq!(lookup("配置"), Some("Config"));
        assert_eq!(lookup("确认删除"), Some("Confirm delete"));
        assert_eq!(lookup("内存"), Some("Memory"));
        assert_eq!(lookup("执行命令"), Some("Execute command"));
        assert_eq!(lookup("已回读 · 回显稳定"), Some("Read back · echo stable"));
        assert_eq!(
            lookup("已填入终端，但 125 秒内未确认回到提示符；可能仍在运行或等待输入。"),
            Some(
                "The command was typed into the terminal, but a return to the prompt was not confirmed within 125 seconds; it may still be running or waiting for input."
            )
        );
        assert_eq!(
            lookup("加密凭据格式无效"),
            Some("Invalid encrypted credential format")
        );
        assert_eq!(
            lookup("背景图尺寸为 0"),
            Some("Background image has zero size")
        );
    }

    #[test]
    fn leaves_real_data_dynamic_messages_and_unknown_text_alone() {
        for raw in [
            "nginx.conf",
            "/var/log/nginx",
            "root@example:22",
            "已上传 report.pdf",
            "已加入 3 个上传任务到 /tmp",
            "某个尚未翻译的界面词",
        ] {
            assert_eq!(lookup(raw), None, "real data must not be translated: {raw}");
        }
    }

    #[test]
    fn every_registered_english_value_is_non_empty_and_different() {
        for zh in [
            "文件",
            "文件夹",
            "服务器监控",
            "审批/执行被取消，没有确认执行。",
            "加密凭据格式无效",
            "背景图尺寸为 0",
        ] {
            let en = lookup(zh).expect("expected an English entry");
            assert!(!en.trim().is_empty());
            assert_ne!(en, zh);
        }
    }

    #[test]
    fn approval_status_and_kind_copy_is_fully_translated() {
        for zh in [
            "执行命令",
            "写入输入行",
            "等待你的决定",
            "已批准",
            "已拒绝",
            "已取消",
            "执行中 · 等待回显",
            "已回读 · 回显稳定",
            "回读失败 / 执行失败",
            "等待回显超时",
            "等待你在审批窗口做出决定。",
            "已通过审批（写入输入行类请求需用户再按回车才会执行）。",
            "未获批准，没有执行。",
            "审批/执行被取消，没有确认执行。",
            "已获批准，命令已填入左侧终端并回车，正在等待回显/提示符。",
            "已把命令填入终端；检测到回显变化并回到提示符、屏幕稳定。",
            "命令已请求执行，但终端断开、标签关闭或发送失败，未确认执行结果。",
            "已填入终端，但 125 秒内未确认回到提示符；可能仍在运行或等待输入。",
        ] {
            let en = lookup(zh).unwrap_or_else(|| panic!("missing English approval entry: {zh}"));
            assert!(
                !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "untranslated approval copy: {zh} => {en}"
            );
        }
    }
}
