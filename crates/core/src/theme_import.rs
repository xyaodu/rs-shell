//! 终端配色导入：解析 iTerm2 `.itermcolors`（plist XML）与
//! Alacritty 配色（TOML / YAML 子集）为统一的 [`TerminalPalette`]。
//!
//! 解析是手写的容错子集解析，不引入 plist / TOML / YAML 依赖：
//! 只提取颜色字段，忽略其余内容。导入文件是外部数据，解析结果
//! 只是颜色值，不含任何可执行语义；所有颜色都校验为 `#RRGGBB`。

use serde::{Deserialize, Serialize};

/// 一套终端配色，颜色均为 `#RRGGBB`（大写十六进制）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalPalette {
    pub name: String,
    pub foreground: String,
    pub background: String,
    pub cursor: String,
    /// ANSI 16 色：0–7 为 normal，8–15 为 bright。
    pub ansi: [String; 16],
}

/// 校验并规范化颜色值：接受 `#RRGGBB`、`0xRRGGBB`、裸 `RRGGBB`
/// 与 `#RGB` 简写，输出 `#RRGGBB`。
pub fn normalize_hex_color(value: &str) -> Result<String, String> {
    let raw = value.trim().trim_matches(|c| c == '"' || c == '\'');
    let hex = raw
        .strip_prefix('#')
        .or_else(|| raw.strip_prefix("0x"))
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    let expanded;
    let hex = if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        expanded = hex.chars().flat_map(|c| [c, c]).collect::<String>();
        &expanded
    } else {
        hex
    };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("颜色值无效（应为 #RRGGBB）：`{value}`"));
    }
    Ok(format!("#{}", hex.to_ascii_uppercase()))
}

#[derive(Default)]
struct PaletteBuilder {
    name: Option<String>,
    foreground: Option<String>,
    background: Option<String>,
    cursor: Option<String>,
    ansi: [Option<String>; 16],
}

impl PaletteBuilder {
    fn finish(self, default_name: &str) -> Result<TerminalPalette, String> {
        let mut missing = Vec::new();
        let mut ansi: [String; 16] = Default::default();
        for (i, slot) in self.ansi.into_iter().enumerate() {
            match slot {
                Some(color) => ansi[i] = color,
                None => missing.push(format!("ANSI {i}")),
            }
        }
        if !missing.is_empty() {
            return Err(format!("配色缺少颜色：{}", missing.join("、")));
        }
        // 前景/背景/光标缺失时用 ANSI 色兜底，而不是拒绝整个导入。
        let foreground = self.foreground.unwrap_or_else(|| ansi[7].clone());
        let background = self.background.unwrap_or_else(|| ansi[0].clone());
        let cursor = self.cursor.unwrap_or_else(|| foreground.clone());
        Ok(TerminalPalette {
            name: self
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| default_name.to_string()),
            foreground,
            background,
            cursor,
            ansi,
        })
    }
}

// ---------------------------------------------------------------------------
// iTerm2 (.itermcolors plist XML)
// ---------------------------------------------------------------------------

/// 解析 iTerm2 配色文件（plist XML）。
///
/// 读取 `Ansi 0 Color` … `Ansi 15 Color`、`Foreground Color`、
/// `Background Color`、`Cursor Color` 各 dict 里的
/// Red/Green/Blue Component（0.0–1.0 浮点）。16 个 ANSI 色缺一不可；
/// 前景/背景/光标缺失时分别用 ANSI 7 / ANSI 0 / 前景色兜底。
pub fn parse_iterm2_colors(text: &str) -> Result<TerminalPalette, String> {
    let mut builder = PaletteBuilder::default();
    builder.name = plist_string_value(text, "Name");
    for i in 0..16 {
        builder.ansi[i] = plist_color(text, &format!("Ansi {i} Color"))?;
    }
    builder.foreground = plist_color(text, "Foreground Color")?;
    builder.background = plist_color(text, "Background Color")?;
    builder.cursor = plist_color(text, "Cursor Color")?;
    builder.finish("iTerm2 配色")
}

/// 取 `<key>{key}</key>` 后紧跟的 `<dict>…</dict>` 片段。
fn plist_dict_after_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let key_tag = format!("<key>{key}</key>");
    let after_key = &text[text.find(&key_tag)? + key_tag.len()..];
    let dict_start = after_key.find("<dict>")? + "<dict>".len();
    let dict_end = after_key[dict_start..].find("</dict>")? + dict_start;
    Some(&after_key[dict_start..dict_end])
}

fn plist_string_value(text: &str, key: &str) -> Option<String> {
    let key_tag = format!("<key>{key}</key>");
    let after_key = &text[text.find(&key_tag)? + key_tag.len()..];
    let start = after_key.find("<string>")? + "<string>".len();
    let end = after_key[start..].find("</string>")? + start;
    Some(after_key[start..end].trim().to_string())
}

/// 读取某个颜色 dict 的 RGB 分量；键不存在返回 `Ok(None)`，
/// 存在但分量缺失/非法返回 `Err`。
fn plist_color(text: &str, key: &str) -> Result<Option<String>, String> {
    let Some(dict) = plist_dict_after_key(text, key) else {
        return Ok(None);
    };
    let mut rgb = [0u8; 3];
    for (i, component) in ["Red Component", "Green Component", "Blue Component"]
        .into_iter()
        .enumerate()
    {
        let value =
            plist_number(dict, component).ok_or_else(|| format!("`{key}` 缺少 {component}"))?;
        if !value.is_finite() {
            return Err(format!("`{key}` 的 {component} 不是有效数字"));
        }
        rgb[i] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    Ok(Some(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])))
}

/// 读取 `<key>{key}</key>` 后 `<real>` / `<integer>` 里的数字。
fn plist_number(dict: &str, key: &str) -> Option<f64> {
    let key_tag = format!("<key>{key}</key>");
    let after_key = &dict[dict.find(&key_tag)? + key_tag.len()..];
    for tag in ["real", "integer"] {
        let open = format!("<{tag}>");
        if let Some(start) = after_key.find(&open) {
            let start = start + open.len();
            let end = after_key[start..].find(&format!("</{tag}>"))? + start;
            return after_key[start..end].trim().parse().ok();
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Alacritty (TOML / YAML 子集)
// ---------------------------------------------------------------------------

const COLOR_NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// 解析 Alacritty 配色（TOML 或 YAML 子集）。
///
/// 支持 `[colors.primary]` 的 background/foreground、`[colors.cursor]`
/// 的 cursor、`[colors.normal]` / `[colors.bright]` 的 black…white，
/// 以及等价的 YAML 缩进写法与点分键；颜色值支持 `0xRRGGBB` 与
/// `#RRGGBB`（带引号或不带）。其余字段（selection、dim 等）忽略。
/// 16 个 ANSI 色缺一不可；前景/背景/光标缺失时兜底规则同
/// [`parse_iterm2_colors`]。
pub fn parse_alacritty_colors(text: &str) -> Result<TerminalPalette, String> {
    let mut builder = PaletteBuilder::default();
    // 当前段路径：TOML 由 [a.b] 头设定，YAML 由缩进栈维护。
    let mut toml_section: Vec<String> = Vec::new();
    let mut yaml_stack: Vec<(usize, String)> = Vec::new();

    for raw_line in text.lines() {
        let line = strip_comment(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // TOML 段头：[colors.primary]
        if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            toml_section = header
                .split('.')
                .map(|part| part.trim().trim_matches('"').to_ascii_lowercase())
                .collect();
            yaml_stack.clear();
            continue;
        }

        let Some((key, value)) = split_assignment(trimmed) else {
            continue;
        };
        let key = key.trim().trim_matches(|c| c == '"' || c == '\'');
        let value = value.trim();

        if value.is_empty() {
            // YAML 段：`colors:` / `  primary:`，按缩进维护路径栈。
            let indent = line.len() - line.trim_start().len();
            while yaml_stack.last().is_some_and(|(i, _)| *i >= indent) {
                yaml_stack.pop();
            }
            yaml_stack.push((indent, key.to_ascii_lowercase()));
            toml_section.clear();
            continue;
        }

        let mut path: Vec<String> = if !toml_section.is_empty() {
            toml_section.clone()
        } else {
            yaml_stack.iter().map(|(_, k)| k.clone()).collect()
        };
        // 点分键：colors.normal.black = "..."
        let key_parts: Vec<String> = key
            .split('.')
            .map(|part| part.trim().to_ascii_lowercase())
            .collect();
        path.extend(key_parts);

        if value.starts_with('{') {
            // TOML 内联表：normal = { black = "0x000000", ... }
            for pair in value.trim_matches(|c| c == '{' || c == '}').split(',') {
                if let Some((inner_key, inner_value)) = split_assignment(pair.trim()) {
                    let mut inner_path = path.clone();
                    inner_path.push(inner_key.trim().to_ascii_lowercase());
                    apply_alacritty_value(&mut builder, &inner_path, inner_value.trim())?;
                }
            }
        } else {
            apply_alacritty_value(&mut builder, &path, value)?;
        }
    }

    builder.finish("Alacritty 配色")
}

fn apply_alacritty_value(
    builder: &mut PaletteBuilder,
    path: &[String],
    value: &str,
) -> Result<(), String> {
    let Some((key, parents)) = path.split_last() else {
        return Ok(());
    };
    let parent = parents.last().map(String::as_str).unwrap_or_default();
    let slot: &mut Option<String> = match (parent, key.as_str()) {
        ("primary", "foreground") => &mut builder.foreground,
        ("primary", "background") => &mut builder.background,
        ("cursor", "cursor") | ("primary", "cursor") => &mut builder.cursor,
        ("normal", name) => match COLOR_NAMES.iter().position(|c| *c == name) {
            Some(i) => &mut builder.ansi[i],
            None => return Ok(()),
        },
        ("bright", name) => match COLOR_NAMES.iter().position(|c| *c == name) {
            Some(i) => &mut builder.ansi[i + 8],
            None => return Ok(()),
        },
        _ => {
            if key == "name" && builder.name.is_none() {
                builder.name = Some(
                    value
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_string(),
                );
            }
            return Ok(());
        }
    };
    *slot = Some(normalize_hex_color(value).map_err(|e| format!("`{}` 的{e}", path.join(".")))?);
    Ok(())
}

/// 拆分 `key = value`（TOML）或 `key: value`（YAML）。
/// YAML 值里可能含 `:`（如 URL），只切第一个分隔符；
/// 含 `=` 的行优先按 TOML 切。
fn split_assignment(line: &str) -> Option<(&str, &str)> {
    if let Some((key, value)) = line.split_once('=') {
        return Some((key, value));
    }
    line.split_once(':')
}

/// 去掉行尾注释。引号内的 `#` 不算注释；`#RRGGBB` 形式的颜色
/// （`#` 后跟 6 位十六进制）也不当注释，容忍 YAML 里未加引号的写法。
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double => {
                let rest = &line[i + 1..];
                let mut rest_chars = rest.chars();
                let is_hex_color = rest_chars.by_ref().take(6).count() == 6
                    && rest.chars().take(6).all(|c| c.is_ascii_hexdigit())
                    && rest_chars.next().is_none_or(|c| !c.is_ascii_hexdigit());
                if !is_hex_color {
                    return line[..i].trim_end();
                }
            }
            _ => {}
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iterm2_sample() -> String {
        // ANSI i 的颜色取 (i*16, i*8, 255-i*16) 便于核对。
        let mut text = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n",
        );
        let mut push_color = |text: &mut String, key: &str, r: f64, g: f64, b: f64| {
            text.push_str(&format!(
                "<key>{key}</key>\n<dict>\n\
                 <key>Color Space</key>\n<string>sRGB</string>\n\
                 <key>Red Component</key>\n<real>{r}</real>\n\
                 <key>Green Component</key>\n<real>{g}</real>\n\
                 <key>Blue Component</key>\n<real>{b}</real>\n\
                 </dict>\n"
            ));
        };
        for i in 0..16 {
            push_color(
                &mut text,
                &format!("Ansi {i} Color"),
                i as f64 * 16.0 / 255.0,
                i as f64 * 8.0 / 255.0,
                (255 - i * 16) as f64 / 255.0,
            );
        }
        push_color(&mut text, "Foreground Color", 1.0, 1.0, 1.0);
        push_color(&mut text, "Background Color", 0.0, 0.0, 0.0);
        push_color(&mut text, "Cursor Color", 1.0, 0.0, 0.0);
        text.push_str("</dict>\n</plist>\n");
        text
    }

    #[test]
    fn parse_iterm2_sample() {
        let palette = parse_iterm2_colors(&iterm2_sample()).unwrap();
        assert_eq!(palette.foreground, "#FFFFFF");
        assert_eq!(palette.background, "#000000");
        assert_eq!(palette.cursor, "#FF0000");
        assert_eq!(palette.ansi[0], "#0000FF");
        assert_eq!(palette.ansi[1], "#1008EF");
        assert_eq!(palette.ansi[15], "#F0780F");
    }

    #[test]
    fn parse_iterm2_missing_ansi_is_error() {
        let err = parse_iterm2_colors("<plist><dict></dict></plist>").unwrap_err();
        assert!(err.contains("ANSI 0"), "{err}");
        assert!(err.contains("ANSI 15"), "{err}");
    }

    const ALACRITTY_TOML: &str = r##"
# 示例配色
[colors.primary]
background = "0x1a1b26"
foreground = "#c0caf5"

[colors.cursor]
cursor = "#f7768e"
text = "#1a1b26"

[colors.normal]
black = "0x15161e"
red = "0xf7768e"
green = "0x9ece6a"
yellow = "0xe0af68"
blue = "0x7aa2f7"
magenta = "0xbb9af7"
cyan = "0x7dcfff"
white = "0xa9b1d6"

[colors.bright]
black = "0x414868"
red = "0xf7768e"
green = "0x9ece6a"
yellow = "0xe0af68"
blue = "0x7aa2f7"
magenta = "0xbb9af7"
cyan = "0x7dcfff"
white = "0xc0caf5"
"##;

    #[test]
    fn parse_alacritty_toml_sample() {
        let palette = parse_alacritty_colors(ALACRITTY_TOML).unwrap();
        assert_eq!(palette.background, "#1A1B26");
        assert_eq!(palette.foreground, "#C0CAF5");
        assert_eq!(palette.cursor, "#F7768E");
        assert_eq!(palette.ansi[0], "#15161E");
        assert_eq!(palette.ansi[7], "#A9B1D6");
        assert_eq!(palette.ansi[8], "#414868");
        assert_eq!(palette.ansi[15], "#C0CAF5");
    }

    #[test]
    fn parse_alacritty_yaml_sample() {
        let yaml = r##"
colors:
  primary:
    background: '#282828'
    foreground: '#ebdbb2'
  normal:
    black:   '#282828'
    red:     '#cc241d'
    green:   '#98971a'
    yellow:  '#d79921'
    blue:    '#458588'
    magenta: '#b16286'
    cyan:    '#689d6a'
    white:   '#a89984'
  bright:
    black:   '#928374'
    red:     '#fb4934'
    green:   '#b8bb26'
    yellow:  '#fabd2f'
    blue:    '#83a598'
    magenta: '#d3869b'
    cyan:    '#8ec07c'
    white:   '#ebdbb2'
"##;
        let palette = parse_alacritty_colors(yaml).unwrap();
        assert_eq!(palette.background, "#282828");
        assert_eq!(palette.foreground, "#EBDBB2");
        // 无 cursor 时用前景色兜底。
        assert_eq!(palette.cursor, "#EBDBB2");
        assert_eq!(palette.ansi[1], "#CC241D");
        assert_eq!(palette.ansi[9], "#FB4934");
    }

    #[test]
    fn parse_alacritty_rejects_bad_hex_and_missing() {
        let bad = ALACRITTY_TOML.replace("0x15161e", "not-a-color");
        assert!(parse_alacritty_colors(&bad).is_err());

        let err =
            parse_alacritty_colors("[colors.primary]\nbackground = \"#000000\"\n").unwrap_err();
        assert!(err.contains("ANSI"), "{err}");
    }

    #[test]
    fn normalize_hex_color_forms() {
        assert_eq!(normalize_hex_color("#a1b2c3").unwrap(), "#A1B2C3");
        assert_eq!(normalize_hex_color("0xA1B2C3").unwrap(), "#A1B2C3");
        assert_eq!(normalize_hex_color("'#abc'").unwrap(), "#AABBCC");
        for bad in ["#12345", "#1234567", "#gggggg", "", "red"] {
            assert!(normalize_hex_color(bad).is_err(), "应拒绝 `{bad}`");
        }
    }
}
