//! English dictionary for common / general-purpose UI terms shared across the
//! whole app.
//!
//! Domain-specific strings belong in `en_app`, `en_ai`, `en_files` (and any
//! future modules), which the main lookup consults in order. Add shared words
//! here; keep `lookup` infallible.

/// Look up the English rendering for a Chinese source string. Returns `None`
/// when no translation is registered yet; the caller then falls back to the
/// Chinese original.
pub fn lookup(zh: &str) -> Option<&'static str> {
    Some(match zh {
        "确定" => "OK",
        "确认" => "Confirm",
        "取消" => "Cancel",
        "关闭" => "Close",
        "保存" => "Save",
        "删除" => "Delete",
        "添加" => "Add",
        "新建" => "New",
        "编辑" => "Edit",
        "是" => "Yes",
        "否" => "No",
        "应用" => "Apply",
        "重试" => "Retry",
        "刷新" => "Refresh",
        "搜索" => "Search",
        "导入" => "Import",
        "导出" => "Export",
        "启用" => "Enable",
        "禁用" => "Disable",
        "恢复" => "Restore",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "剪切" => "Cut",
        "全选" => "Select All",
        "打开" => "Open",
        "帮助" => "Help",
        "关于" => "About",
        "设置" => "Settings",
        "语言" => "Language",
        "名称" => "Name",
        "路径" => "Path",
        "状态" => "Status",
        "操作" => "Actions",
        "更多" => "More",
        _ => return None,
    })
}
