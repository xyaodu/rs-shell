use crate::i18n::{self, RichText};
use crate::theme;
use crate::widgets::{self, Btn};
use chrono::Local;
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Margin, Pos2, Rect, Rounding, Stroke, Ui, Vec2,
};
use rs_shell_core::config::UiLanguage;
use rs_shell_core::monitor::{
    adaptive_interval_secs, format_bytes, format_rate, is_stale, Metrics, CRITICAL_PERCENT,
    WARN_PERCENT,
};
use std::collections::VecDeque;
use std::time::Instant;

/// History points kept per series (90 points ≈ 3 min at the 2 s base
/// interval; longer when adaptive backoff stretches sampling).
const HISTORY: usize = 90;

fn is_english() -> bool {
    i18n::language() == UiLanguage::En
}

/// English count phrase with the correct singular/plural noun.
fn count_phrase(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

/// CPU core-count pill ("N 核" in Chinese, "N cores" in English).
fn cores_pill(cores: u32, english: bool) -> String {
    if !english {
        return format!(
            "{} 核",
            if cores == 0 {
                "—".to_string()
            } else {
                cores.to_string()
            }
        );
    }
    if cores == 0 {
        "—".to_string()
    } else if cores == 1 {
        "1 core".to_string()
    } else {
        format!("{cores} cores")
    }
}

/// Uptime row in the side info card.
fn uptime_text(days: u64, hours: u64, mins: u64, english: bool) -> String {
    if english {
        format!("{days}d {hours}h {mins}m")
    } else {
        format!("{days}天 {hours}时 {mins}分")
    }
}

struct HistorySample {
    time: String,
    cpu: Option<f32>,
    mem: f32,
    net_in: Option<f64>,
    net_out: Option<f64>,
    load1: f32,
}

pub struct MonitorPanel {
    pub auto: bool,
    pub metrics: Option<Metrics>,
    pub last_probe: Option<Instant>,
    pub error: Option<String>,
    force: bool,
    /// Probes sent since the last successful sample; drives adaptive
    /// backoff so a failing probe is not retried every 2 seconds.
    consecutive_failures: u32,
    /// A probe was sent and no sample has come back yet.
    awaiting_sample: bool,
    cpu: VecDeque<f32>,
    mem: VecDeque<f32>,
    net_in: VecDeque<f32>,
    net_out: VecDeque<f32>,
    history: VecDeque<HistorySample>,
}

impl Default for MonitorPanel {
    fn default() -> Self {
        Self {
            auto: true,
            metrics: None,
            last_probe: None,
            error: None,
            force: false,
            consecutive_failures: 0,
            awaiting_sample: false,
            cpu: VecDeque::new(),
            mem: VecDeque::new(),
            net_in: VecDeque::new(),
            net_out: VecDeque::new(),
            history: VecDeque::new(),
        }
    }
}

impl MonitorPanel {
    /// Returns true when it is time to ask the SSH task for a new sample.
    /// The caller decides whether the monitor view is currently visible.
    pub fn wants_probe(&self, connected: bool) -> bool {
        if !connected {
            return false;
        }
        if self.force {
            return true;
        }
        if !self.auto {
            return false;
        }
        match self.last_probe {
            None => true,
            Some(t) => {
                t.elapsed().as_secs_f32() >= adaptive_interval_secs(self.consecutive_failures)
            }
        }
    }

    pub fn mark_probe(&mut self) {
        self.force = false;
        // Sending another probe while the previous one never produced a
        // sample counts as a failure and stretches the next interval.
        if self.awaiting_sample {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        }
        self.awaiting_sample = true;
        self.last_probe = Some(Instant::now());
    }

    /// Record a probe failure reported by the session layer. Not wired up
    /// yet (probe errors are currently silent); backoff already works via
    /// unanswered probes in `mark_probe`.
    #[allow(dead_code)]
    pub fn note_error(&mut self, error: String) {
        self.error = Some(error);
        self.awaiting_sample = false;
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
    }

    pub fn request_refresh(&mut self) {
        self.force = true;
    }

    /// Recent history for the compact performance sidebar charts (oldest →
    /// newest). Values are already in display units: percent for CPU/memory
    /// and bytes/second for network.
    pub fn cpu_history(&self) -> Vec<f32> {
        self.cpu.iter().copied().collect()
    }

    pub fn memory_history(&self) -> Vec<f32> {
        self.mem.iter().copied().collect()
    }

    pub fn net_in_history(&self) -> Vec<f32> {
        self.net_in.iter().copied().collect()
    }

    pub fn net_out_history(&self) -> Vec<f32> {
        self.net_out.iter().copied().collect()
    }

    /// Compact read-only snapshot of latest server metrics and recent history
    /// trend for the Agent `read_metrics` tool.
    pub fn summary_json(&self) -> serde_json::Value {
        let Some(metrics) = self.metrics.as_ref() else {
            return serde_json::json!({
                "available": false,
                "error": self.error.clone().unwrap_or_else(|| "尚未采集到监控数据".to_string()),
            });
        };
        let cpu_vals: Vec<f32> = self.history.iter().filter_map(|s| s.cpu).collect();
        let mem_vals: Vec<f32> = self.history.iter().map(|s| s.mem).collect();
        let stats = |vals: &[f32]| {
            if vals.is_empty() {
                serde_json::Value::Null
            } else {
                let min = vals.iter().copied().fold(f32::INFINITY, f32::min);
                let max = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let avg = vals.iter().sum::<f32>() / vals.len() as f32;
                serde_json::json!({
                    "samples": vals.len(),
                    "min": (min * 10.0).round() / 10.0,
                    "max": (max * 10.0).round() / 10.0,
                    "avg": (avg * 10.0).round() / 10.0,
                })
            }
        };
        let disks: Vec<serde_json::Value> = metrics
            .disks
            .iter()
            .take(16)
            .map(|d| {
                let pct = if d.total > 0 {
                    ((d.used as f64 / d.total as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                serde_json::json!({
                    "mount": d.mount,
                    "used": format_bytes(d.used),
                    "total": format_bytes(d.total),
                    "used_percent": pct,
                })
            })
            .collect();
        let age_secs = metrics
            .collected_at
            .map(|at| at.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        serde_json::json!({
            "available": true,
            "sample_age_secs": (age_secs * 10.0).round() / 10.0,
            "stale": is_stale(age_secs, self.auto),
            "critical_usage": metrics.has_critical_usage(),
            "uptime_secs": metrics.uptime_secs,
            "cores": metrics.cores,
            "load": [metrics.load1, metrics.load5, metrics.load15],
            "cpu_percent": metrics.cpu_percent,
            "mem_used_percent": (metrics.mem_percent() * 10.0).round() / 10.0,
            "mem_total": format_bytes(metrics.mem_total),
            "mem_available": format_bytes(metrics.mem_available),
            "net_iface": metrics.net_iface,
            "net_rx_rate": metrics.net_rx_bps.map(format_rate),
            "net_tx_rate": metrics.net_tx_bps.map(format_rate),
            "disks": disks,
            "recent_trend": {
                "samples": self.history.len(),
                "cpu_percent": stats(&cpu_vals),
                "mem_used_percent": stats(&mem_vals),
            },
        })
    }

    pub fn push(&mut self, metrics: Metrics) {
        Self::push_chart(&mut self.cpu, metrics.cpu_percent.unwrap_or(0.0));
        Self::push_chart(&mut self.mem, metrics.mem_percent());
        Self::push_chart(&mut self.net_in, metrics.net_rx_bps.unwrap_or(0.0) as f32);
        Self::push_chart(&mut self.net_out, metrics.net_tx_bps.unwrap_or(0.0) as f32);
        if self.history.len() >= HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(HistorySample {
            time: Local::now().format("%H:%M:%S").to_string(),
            cpu: metrics.cpu_percent,
            mem: metrics.mem_percent(),
            net_in: metrics.net_rx_bps,
            net_out: metrics.net_tx_bps,
            load1: metrics.load1,
        });
        self.metrics = Some(metrics);
        self.error = None;
        self.awaiting_sample = false;
        self.consecutive_failures = 0;
    }

    fn push_chart(list: &mut VecDeque<f32>, value: f32) {
        if list.len() >= HISTORY {
            list.pop_front();
        }
        list.push_back(value);
    }

    /// Draw the full monitor view. Returns true when the user asked to hide it
    /// (the caller switches back to the terminal view).
    pub fn draw(&mut self, ui: &mut Ui, connected: bool, title: &str, subtitle: &str) -> bool {
        let mut hide = false;
        let avail_width = ui.available_width();
        let avail_height = ui.available_height();
        egui::Frame::none()
            .fill(theme::bg())
            .inner_margin(Margin::symmetric(16.0, 12.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("monitor-scroll")
                    .auto_shrink([false, false])
                    .max_height((avail_height - 28.0).max(120.0))
                    .show(ui, |ui| {
                        ui.set_width((avail_width - 32.0).max(240.0));
                        self.draw_header(ui, connected, title, subtitle, &mut hide);
                        ui.add_space(8.0);
                        if !connected {
                            placeholder(
                                ui,
                                "连接后可查看 CPU / 内存 / 磁盘 / 网络监控。",
                                "采样只读取系统状态，不会修改服务器。",
                            );
                            return;
                        }
                        if let Some(error) = &self.error {
                            egui::Frame::none()
                                .fill(theme::alpha(theme::danger(), 12))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(Margin::symmetric(10.0, 7.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(if is_english() {
                                                format!("Sampling failed: {error}")
                                            } else {
                                                format!("采样失败：{error}")
                                            })
                                            .size(11.0)
                                            .color(theme::danger()),
                                        )
                                        .wrap(),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                        let Some(metrics) = self.metrics.clone() else {
                            placeholder(
                                ui,
                                "正在采集第一帧…",
                                "CPU 与网络速率根据相邻两次采样计算，首次采样仅用于建立基准。",
                            );
                            return;
                        };
                        self.draw_cards(ui, &metrics);
                        ui.add_space(8.0);
                        self.draw_charts(ui, &metrics);
                        ui.add_space(8.0);
                        draw_probe_tags(ui);
                        ui.add_space(8.0);
                        self.draw_detail_blocks(ui, &metrics);
                        ui.add_space(8.0);
                        self.draw_history(ui);
                    });
            });
        hide
    }

    fn draw_header(
        &mut self,
        ui: &mut Ui,
        connected: bool,
        title: &str,
        subtitle: &str,
        hide: &mut bool,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("服务器监控")
                    .font(theme::heading_font(14.0))
                    .color(theme::text()),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{title} · {subtitle}"))
                        .font(theme::mono_font(11.0))
                        .color(theme::muted()),
                )
                .truncate(),
            )
            .on_hover_text(format!("{title} · {subtitle}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::small_button(ui, i18n::tr("隐藏"), Btn::Ghost).clicked() {
                    *hide = true;
                }
                if ui
                    .add_enabled_ui(connected, |ui| {
                        widgets::small_button(ui, i18n::tr("立即刷新"), Btn::Ghost)
                    })
                    .inner
                    .clicked()
                {
                    self.request_refresh();
                }
                let interval = adaptive_interval_secs(self.consecutive_failures);
                let auto_label = if is_english() {
                    format!("Auto ({interval:.0} s)")
                } else {
                    format!("自动 ({interval:.0} s)")
                };
                widgets::checkbox(ui, &mut self.auto, &auto_label);
                let last = self
                    .metrics
                    .as_ref()
                    .and_then(|metrics| metrics.collected_at)
                    .or(self.last_probe);
                let age = last.map(|at| at.elapsed().as_secs_f32());
                let stale = connected && age.is_some_and(|age| is_stale(age, self.auto));
                let label = match (last, age) {
                    (Some(_), Some(age)) if stale && is_english() => {
                        format!("Stale data · last sample {age:.0} s ago")
                    }
                    (Some(_), Some(age)) if stale => {
                        format!("数据已过期 · 上次采样 {age:.0} 秒前")
                    }
                    (Some(_), Some(age)) if is_english() => {
                        format!("Last sample {age:.1} s ago")
                    }
                    (Some(_), Some(age)) => format!("上次采样 {age:.1} 秒前"),
                    _ => i18n::tr("等待首次采样").to_string(),
                };
                // Stale is weakened to warn (not danger): the text itself
                // says 数据已过期, colour only needs to catch the eye.
                ui.label(RichText::new(label).size(10.0).color(if stale {
                    theme::warn()
                } else {
                    theme::faint()
                }));
            });
        });
    }

    fn draw_cards(&self, ui: &mut Ui, metrics: &Metrics) {
        ui.columns(4, |columns| {
            let cpu_value = metrics
                .cpu_percent
                .map(|value| format!("{value:.0}"))
                .unwrap_or_else(|| "—".into());
            metric_card(
                &mut columns[0],
                "CPU",
                &cores_pill(metrics.cores, is_english()),
                &cpu_value,
                if metrics.cpu_percent.is_some() {
                    "%"
                } else {
                    ""
                },
                &if is_english() {
                    format!(
                        "Load {:.2} / {:.2} / {:.2}",
                        metrics.load1, metrics.load5, metrics.load15
                    )
                } else {
                    format!(
                        "负载 {:.2} / {:.2} / {:.2}",
                        metrics.load1, metrics.load5, metrics.load15
                    )
                },
                metrics.cpu_percent.map(|value| value / 100.0),
                metrics
                    .cpu_percent
                    .is_some_and(|value| value >= WARN_PERCENT),
            );
            metric_card(
                &mut columns[1],
                "内存",
                &format!(
                    "Swap {}",
                    format_bytes(metrics.swap_total.saturating_sub(metrics.swap_free))
                ),
                &format!("{:.0}", metrics.mem_percent()),
                "%",
                &format!(
                    "{} / {}",
                    format_bytes(metrics.mem_used()),
                    format_bytes(metrics.mem_total)
                ),
                Some(metrics.mem_percent() / 100.0),
                metrics.mem_percent() >= WARN_PERCENT,
            );
            metric_card(
                &mut columns[2],
                "磁盘",
                if metrics.disk_mount.is_empty() {
                    "/"
                } else {
                    &metrics.disk_mount
                },
                &format!("{:.0}", metrics.disk_percent()),
                "%",
                &format!(
                    "{} / {}",
                    format_bytes(metrics.disk_used),
                    format_bytes(metrics.disk_total)
                ),
                Some(metrics.disk_percent() / 100.0),
                metrics.disk_percent() >= WARN_PERCENT,
            );
            metric_card(
                &mut columns[3],
                "网络",
                if metrics.net_iface.is_empty() {
                    i18n::tr("非 lo")
                } else {
                    &metrics.net_iface
                },
                &format!(
                    "↓ {}  ↑ {}",
                    metrics
                        .net_rx_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "—".into()),
                    metrics
                        .net_tx_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "—".into())
                ),
                "",
                &if is_english() {
                    format!(
                        "Total ↓{} ↑{}",
                        format_bytes(metrics.net_rx_total),
                        format_bytes(metrics.net_tx_total)
                    )
                } else {
                    format!(
                        "累计 ↓{} ↑{}",
                        format_bytes(metrics.net_rx_total),
                        format_bytes(metrics.net_tx_total)
                    )
                },
                None,
                false,
            );
        });
    }

    fn draw_charts(&self, ui: &mut Ui, metrics: &Metrics) {
        let total = ui.available_width();
        let gap = 8.0;
        let side = if total > 760.0 {
            210.0
        } else {
            (total * 0.28).clamp(120.0, 180.0)
        };
        let remaining = (total - side - gap * 3.0).max(120.0);
        let unit = remaining / 3.2;
        let widths = [unit, unit, unit * 1.2, side];
        let mem_trend = i18n::tr(match (self.mem.front(), self.mem.back()) {
            (Some(first), Some(last)) if self.mem.len() >= 3 => {
                if *last - *first > 2.0 {
                    "缓慢上升"
                } else if *first - *last > 2.0 {
                    "缓慢下降"
                } else {
                    "基本平稳"
                }
            }
            _ => "采样中",
        });
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.horizontal(|ui| {
                for (index, width) in widths.iter().enumerate() {
                    ui.allocate_ui_with_layout(
                        Vec2::new(*width, 138.0),
                        Layout::top_down(Align::Min),
                        |ui| match index {
                            0 => line_chart_card(
                                ui,
                                "CPU %",
                                &if is_english() {
                                    format!(
                                        "Last 3 min · {}",
                                        count_phrase(self.cpu.len(), "point", "points")
                                    )
                                } else {
                                    format!("近 3 分钟 · {} 点", self.cpu.len())
                                },
                                &self.cpu,
                                Some(100.0),
                                theme::accent(),
                            ),
                            1 => line_chart_card(
                                ui,
                                "内存 %",
                                &format!("{:.0}% · {}", metrics.mem_percent(), mem_trend),
                                &self.mem,
                                Some(100.0),
                                theme::blue(),
                            ),
                            2 => dual_chart_card(ui, &self.net_in, &self.net_out),
                            _ => side_info_card(ui, metrics),
                        },
                    );
                }
            });
        });
    }

    fn draw_detail_blocks(&self, ui: &mut Ui, metrics: &Metrics) {
        let total = ui.available_width();
        let gap = 8.0;
        let right = if total > 760.0 {
            350.0
        } else {
            (total * 0.44).clamp(180.0, 300.0)
        };
        let left = (total - right - gap).max(160.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(left, 168.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        block(
                            ui,
                            "本次采样输出",
                            "合并单次 exec · 只读",
                            |ui| {
                                let raw = metrics.raw_output.clone();
                                egui::ScrollArea::vertical()
                                    .id_salt("raw-probe")
                                    .auto_shrink([false, false])
                                    .max_height(120.0)
                                    .show(ui, |ui| {
                                        for line in
                                            raw.lines().filter(|line| !line.trim().is_empty())
                                        {
                                            let trimmed = line.trim_start();
                                            let (color, text) = if let Some(rest) =
                                                trimmed.strip_prefix("###")
                                            {
                                                let mut parts = rest.splitn(2, char::is_whitespace);
                                                let name = parts.next().unwrap_or("");
                                                let value = parts.next().unwrap_or("").trim();
                                                (
                                                    theme::faint(),
                                                    format!("### {:<8} {}", name, value),
                                                )
                                            } else {
                                                (theme::text_dim(), trimmed.to_string())
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(text)
                                                        .font(theme::mono_font(10.0))
                                                        .color(color),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    });
                            },
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right, 168.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        block(ui, "解析口径", "差值 · 不落盘", |ui| {
                            let rows = [
                                ("CPU", "stat 相邻采样差值".to_string()),
                                ("内存", "MemAvailable / MemTotal".to_string()),
                                ("磁盘", "df -P 的根分区 /".to_string()),
                                (
                                    "网络",
                                    if metrics.net_iface.is_empty() {
                                        i18n::tr("非 lo 接口 rx / tx 差值").to_string()
                                    } else if is_english() {
                                        format!("{} rx / tx delta", metrics.net_iface)
                                    } else {
                                        format!("{} rx / tx 差值", metrics.net_iface)
                                    },
                                ),
                                ("负载", "loadavg 1 / 5 / 15".to_string()),
                                ("首帧", "无速率，显示 —".to_string()),
                                ("缓存", format!("内存 {HISTORY} 点，不写磁盘")),
                            ];
                            egui::Grid::new("parse-spec")
                                .num_columns(2)
                                .spacing([12.0, 5.0])
                                .show(ui, |ui| {
                                    for (label, value) in rows {
                                        ui.label(
                                            RichText::new(label).size(10.0).color(theme::muted()),
                                        );
                                        ui.label(
                                            RichText::new(value)
                                                .font(theme::mono_font(10.0))
                                                .color(theme::text_dim()),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    },
                );
            });
        });
    }

    fn draw_history(&self, ui: &mut Ui) {
        let subtitle = if is_english() {
            format!(
                "Every {:.0} s · this terminal only",
                adaptive_interval_secs(self.consecutive_failures)
            )
        } else {
            format!(
                "每 {:.0} 秒刷新 · 仅当前终端",
                adaptive_interval_secs(self.consecutive_failures)
            )
        };
        block(ui, "最近采样", &subtitle, |ui| {
            let width = ui.available_width();
            let fracs = [0.13, 0.13, 0.13, 0.22, 0.22, 0.17];
            let headers = [
                i18n::tr("时间"),
                "CPU",
                i18n::tr("内存"),
                i18n::tr("网络 入"),
                i18n::tr("网络 出"),
                i18n::tr("负载 1m"),
            ];
            table_row(ui, width, &fracs, &headers, true);
            if self.history.is_empty() {
                monitor_empty_state(
                    ui,
                    i18n::tr("暂无采样记录"),
                    if is_english() {
                        "Samples will appear here after the first probe."
                    } else {
                        "首次采样后，记录会出现在这里。"
                    },
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("monitor-history")
                    .max_height(150.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for sample in self.history.iter().rev() {
                            table_row(
                                ui,
                                width,
                                &fracs,
                                &[
                                    &sample.time,
                                    &sample
                                        .cpu
                                        .map(|value| format!("{value:.0}%"))
                                        .unwrap_or_else(|| "—".into()),
                                    &format!("{:.0}%", sample.mem),
                                    &sample.net_in.map(format_rate).unwrap_or_else(|| "—".into()),
                                    &sample
                                        .net_out
                                        .map(format_rate)
                                        .unwrap_or_else(|| "—".into()),
                                    &format!("{:.2}", sample.load1),
                                ],
                                false,
                            );
                        }
                    });
            }
        });
    }
}

fn placeholder(ui: &mut Ui, title: &str, hint: &str) {
    ui.add_space(24.0);
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(16.0, 20.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            monitor_empty_state(ui, title, hint);
        });
}

/// Unified empty state: line pulse icon + one line + hint, centred.
/// (No primary action here: connecting / waiting happens in the header.)
fn monitor_empty_state(ui: &mut Ui, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
        ui.painter().rect_stroke(
            rect,
            Rounding::same(12.0),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 90)),
        );
        let c = rect.center();
        widgets::paint_icon_line(
            ui.painter(),
            &[
                Pos2::new(c.x - 9.0, c.y),
                Pos2::new(c.x - 3.5, c.y),
                Pos2::new(c.x - 1.0, c.y - 6.0),
                Pos2::new(c.x + 2.0, c.y + 6.0),
                Pos2::new(c.x + 4.0, c.y),
                Pos2::new(c.x + 9.0, c.y),
            ],
            Stroke::new(1.3_f32, theme::alpha(theme::accent(), 200)),
        );
        ui.add_space(12.0);
        ui.label(
            RichText::new(title)
                .font(theme::heading_font(13.0))
                .color(theme::text_soft()),
        );
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(hint).size(11.0).color(theme::muted())).wrap());
    });
}

fn metric_card(
    ui: &mut Ui,
    title: &str,
    pill: &str,
    value: &str,
    unit: &str,
    sub: &str,
    progress: Option<f32>,
    warn: bool,
) {
    let critical = progress.is_some_and(|fraction| fraction * 100.0 >= CRITICAL_PERCENT);
    // 明度分层去描边; critical only tints the card and colours value + bar.
    egui::Frame::none()
        .fill(if critical {
            theme::alpha(theme::danger(), 10)
        } else {
            theme::panel_alt()
        })
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(80.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let _ = widgets::badge(
                        ui,
                        pill,
                        theme::muted(),
                        theme::input_bg(),
                        Color32::TRANSPARENT,
                    );
                });
            });
            let value_font = if title == "网络" {
                theme::mono_font(13.0)
            } else {
                theme::mono_font(18.0)
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(value).font(value_font).color(if critical {
                    theme::danger()
                } else if warn {
                    theme::warn()
                } else {
                    theme::text()
                }));
                if !unit.is_empty() {
                    ui.label(RichText::new(unit).size(11.0).color(theme::muted()));
                }
            });
            ui.label(
                RichText::new(sub)
                    .font(theme::mono_font(10.0))
                    .color(theme::faint()),
            );
            if let Some(progress) = progress {
                progress_bar(ui, progress, warn);
            }
        });
}

fn progress_bar(ui: &mut Ui, fraction: f32, warn: bool) {
    let critical = fraction * 100.0 >= CRITICAL_PERCENT;
    ui.add_space(4.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 3.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(1.5), theme::soft());
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let fill = Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() * fraction).max(1.5), rect.height()),
        );
        // Threshold colours at reduced alpha: state, not decoration.
        let color = if critical {
            theme::alpha(theme::danger(), 220)
        } else if warn {
            theme::alpha(theme::warn(), 210)
        } else {
            theme::alpha(theme::accent(), 200)
        };
        ui.painter().rect_filled(fill, Rounding::same(1.5), color);
    }
    // Warn-threshold tick so the bar reads against a known mark.
    let tick_x = rect.left() + rect.width() * (WARN_PERCENT / 100.0);
    ui.painter().line_segment(
        [
            Pos2::new(tick_x, rect.top() - 1.0),
            Pos2::new(tick_x, rect.bottom() + 1.0),
        ],
        Stroke::new(1.0_f32, theme::alpha(theme::faint(), 160)),
    );
}

fn line_chart_card(
    ui: &mut Ui,
    title: &str,
    legend: &str,
    values: &VecDeque<f32>,
    fixed_max: Option<f32>,
    color: Color32,
) {
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(114.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(legend).size(10.0).color(theme::faint()));
                });
            });
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 76.0), egui::Sense::hover());
            let painter = ui.painter();
            draw_grid(painter, rect);
            if values.len() >= 2 {
                let max = fixed_max.unwrap_or_else(|| {
                    values
                        .iter()
                        .fold(1.0f32, |acc, value| acc.max(*value))
                        .max(1.0)
                });
                let points: Vec<Pos2> = values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| chart_point(rect, index, *value, max))
                    .collect();
                fill_under_curve(painter, &points, rect.bottom(), theme::alpha(color, 18));
                painter.add(egui::Shape::line(
                    points,
                    Stroke::new(1.5_f32, theme::alpha(color, 220)),
                ));
            }
        });
}

fn dual_chart_card(ui: &mut Ui, incoming: &VecDeque<f32>, outgoing: &VecDeque<f32>) {
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(114.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("网络 B/s").size(11.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("↑ 出")
                            .size(10.0)
                            .color(theme::alpha(theme::warn(), 210)),
                    );
                    ui.label(
                        RichText::new("↓ 入")
                            .size(10.0)
                            .color(theme::alpha(theme::ok(), 210)),
                    );
                });
            });
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 76.0), egui::Sense::hover());
            let painter = ui.painter();
            draw_grid(painter, rect);
            let count = incoming.len().max(outgoing.len());
            if count >= 2 {
                let max = incoming
                    .iter()
                    .chain(outgoing.iter())
                    .fold(1.0f32, |acc, value| acc.max(*value))
                    * 1.15;
                for (values, color) in [(incoming, theme::ok()), (outgoing, theme::warn())] {
                    if values.len() < 2 {
                        continue;
                    }
                    let points: Vec<Pos2> = values
                        .iter()
                        .enumerate()
                        .map(|(index, value)| chart_point(rect, index, *value, max))
                        .collect();
                    painter.add(egui::Shape::line(
                        points,
                        Stroke::new(1.5_f32, theme::alpha(color, 210)),
                    ));
                }
            }
        });
}

fn chart_point(rect: Rect, index: usize, value: f32, max: f32) -> Pos2 {
    let x = rect.left() + rect.width() * index as f32 / (HISTORY.max(2) - 1) as f32;
    let ratio = if max <= 0.0 {
        0.0
    } else {
        (value / max).clamp(0.0, 1.0)
    };
    let y = rect.bottom() - rect.height() * ratio;
    Pos2::new(x, y)
}

fn draw_grid(painter: &egui::Painter, rect: Rect) {
    for fraction in [0.25, 0.5, 0.75] {
        let y = rect.top() + rect.height() * fraction;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, theme::alpha(theme::soft(), 130)),
        );
    }
}

fn fill_under_curve(painter: &egui::Painter, points: &[Pos2], bottom: f32, color: Color32) {
    if points.len() < 2 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    for index in 0..points.len() - 1 {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(points[index], color);
        mesh.colored_vertex(points[index + 1], color);
        mesh.colored_vertex(Pos2::new(points[index + 1].x, bottom), color);
        mesh.colored_vertex(Pos2::new(points[index].x, bottom), color);
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn side_info_card(ui: &mut Ui, metrics: &Metrics) {
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(114.0);
            let days = metrics.uptime_secs / 86400;
            let hours = (metrics.uptime_secs % 86400) / 3600;
            let mins = (metrics.uptime_secs % 3600) / 60;
            let rows = [
                ("运行时间", uptime_text(days, hours, mins, is_english())),
                (
                    "Swap",
                    format!(
                        "{} / {}",
                        format_bytes(metrics.swap_total.saturating_sub(metrics.swap_free)),
                        format_bytes(metrics.swap_total)
                    ),
                ),
                ("数据源", "/proc · 只读".to_string()),
                ("采样", "2 s · 差值计算".to_string()),
            ];
            for (index, (label, value)) in rows.iter().enumerate() {
                if index > 0 {
                    let (line, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(line, 0.0, theme::alpha(theme::soft(), 140));
                }
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*label).size(10.0).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(value)
                                .font(theme::mono_font(11.0))
                                .color(theme::text_soft()),
                        );
                    });
                });
                ui.add_space(3.0);
            }
        });
}

fn draw_probe_tags(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("采样探针").size(10.0).color(theme::faint()));
        for tag in [
            "/proc/stat",
            "/proc/meminfo",
            "/proc/loadavg",
            "/proc/net/dev",
            "/proc/uptime",
            "df -P /",
        ] {
            let _ = widgets::pill(ui, tag, theme::muted(), theme::input_bg(), None);
        }
        ui.label(
            RichText::new("速率按两次采样计算 · 不统计回环接口 · 仅支持 Linux")
                .size(10.0)
                .color(theme::faint()),
        );
    });
}

fn block(ui: &mut Ui, title: &str, note: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding::same(8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Frame::none()
                .fill(theme::panel3())
                .rounding(Rounding {
                    nw: 8.0,
                    ne: 8.0,
                    sw: 0.0,
                    se: 0.0,
                })
                .inner_margin(Margin::symmetric(12.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(title)
                                .font(theme::heading_font(11.0))
                                .color(theme::text_soft()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(note).size(10.0).color(theme::faint()));
                        });
                    });
                });
            egui::Frame::none()
                .inner_margin(Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add(ui);
                });
        });
}

fn table_row(ui: &mut Ui, width: f32, fracs: &[f32; 6], cells: &[&str], header: bool) {
    let height = if header { 20.0 } else { 20.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    if header {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(4.0, 0.0)),
            Rounding::same(4.0),
            theme::panel3(),
        );
    }
    let font = if header {
        FontId::proportional(10.0)
    } else {
        theme::mono_font(11.0)
    };
    let color = if header {
        theme::faint()
    } else {
        theme::text_dim()
    };
    let mut x = rect.left() + 4.0;
    let usable = rect.width() - 8.0;
    for (index, frac) in fracs.iter().enumerate() {
        let w = usable * frac;
        let value = cells.get(index).copied().unwrap_or("");
        if index == 0 {
            ui.painter().text(
                Pos2::new(x, rect.center().y),
                Align2::LEFT_CENTER,
                value,
                font.clone(),
                if header { color } else { theme::muted() },
            );
        } else {
            ui.painter().text(
                Pos2::new(x + w - 4.0, rect.center().y),
                Align2::RIGHT_CENTER,
                value,
                font.clone(),
                color,
            );
        }
        x += w;
    }
    // No divider line: header 明度 wash separates it from the rows.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_cores_uptime_and_count_phrases() {
        assert_eq!(cores_pill(0, false), "— 核");
        assert_eq!(cores_pill(1, false), "1 核");
        assert_eq!(cores_pill(8, false), "8 核");
        assert_eq!(cores_pill(0, true), "—");
        assert_eq!(cores_pill(1, true), "1 core");
        assert_eq!(cores_pill(8, true), "8 cores");

        assert_eq!(uptime_text(1, 2, 3, false), "1天 2时 3分");
        assert_eq!(uptime_text(1, 2, 3, true), "1d 2h 3m");
        assert_eq!(uptime_text(0, 0, 5, true), "0d 0h 5m");

        assert_eq!(count_phrase(1, "point", "points"), "1 point");
        assert_eq!(count_phrase(5, "point", "points"), "5 points");
    }
}
