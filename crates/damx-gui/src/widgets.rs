use crate::theme::{
    temp_color, ACCENT_COOL, ACCENT_NITRO, BG_ELEVATED, BG_VOID, BORDER_HAIR, TEXT_MUTED,
    TEXT_PRIMARY,
};
use damx_common::FanCurvePoint;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::VecDeque;
use std::f32::consts::TAU;

pub fn paint_metric_bar(ui: &mut Ui, fraction: f32, fill_color: Color32, height: f32) {
    let desired = vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(4), BG_VOID);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER_HAIR),
        egui::StrokeKind::Inside,
    );

    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.01 {
        let filled = Rect::from_min_size(rect.min, vec2(rect.width() * clamped, rect.height()));
        painter.rect_filled(filled, CornerRadius::same(4), fill_color);
    }
}

/// Paints an animated 7-blade turbine fan icon spinning proportional to RPM.
pub fn paint_fan_rotor(ui: &mut Ui, rpm: Option<u32>, time_sec: f64, accent: Color32) {
    let size = 44.0;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let radius = size * 0.44;

    painter.circle_filled(center, radius + 2.0, BG_VOID);
    painter.circle_stroke(center, radius + 2.0, Stroke::new(1.2_f32, BORDER_HAIR));

    let speed_rad_per_sec = match rpm {
        Some(r) if r > 100 => (r as f32 / 550.0).clamp(1.2, 14.0),
        _ => 0.4,
    };
    let base_angle = (time_sec as f32 * speed_rad_per_sec) % TAU;

    let blades = 7;
    for i in 0..blades {
        let a0 = base_angle + (i as f32) * (TAU / blades as f32);
        let a1 = a0 + 0.42;
        let p_hub = center + vec2(a0.cos(), a0.sin()) * (radius * 0.25);
        let p_mid = center + vec2((a0 + 0.18).cos(), (a0 + 0.18).sin()) * (radius * 0.82);
        let p_tip = center + vec2(a1.cos(), a1.sin()) * (radius * 0.92);

        painter.line_segment([p_hub, p_mid], Stroke::new(3.0_f32, accent.gamma_multiply(0.85)));
        painter.line_segment([p_mid, p_tip], Stroke::new(2.2_f32, accent));
    }

    painter.circle_filled(center, radius * 0.24, BG_ELEVATED);
    painter.circle_stroke(center, radius * 0.24, Stroke::new(1.2_f32, accent));
}

/// Paints a crisp 60-second dual-series CPU + GPU thermal history chart.
pub fn paint_temp_history_chart(
    ui: &mut Ui,
    cpu_hist: &VecDeque<f32>,
    gpu_hist: &VecDeque<f32>,
    height: f32,
) {
    let width = ui.available_width().max(260.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(6), BG_VOID);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_HAIR),
        egui::StrokeKind::Inside,
    );

    let pad_left = 36.0;
    let pad_right = 12.0;
    let pad_top = 12.0;
    let pad_bottom = 18.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + pad_left, rect.top() + pad_top),
        pos2(rect.right() - pad_right, rect.bottom() - pad_bottom),
    );

    let min_t = 20.0f32;
    let max_t = 105.0f32;
    let to_y = |t: f32| -> f32 {
        let norm = ((t - min_t) / (max_t - min_t)).clamp(0.0, 1.0);
        plot.bottom() - norm * plot.height()
    };

    // Grid lines at 40, 60, 80, 100°C
    for deg in [40.0, 60.0, 80.0, 100.0] {
        let y = to_y(deg);
        let grid_col = if deg >= 100.0 {
            ACCENT_NITRO.gamma_multiply(0.35)
        } else {
            BORDER_HAIR.gamma_multiply(0.55)
        };
        painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0_f32, grid_col));
        painter.text(
            pos2(rect.left() + 6.0, y),
            Align2::LEFT_CENTER,
            format!("{deg:.0}°"),
            FontId::monospace(10.0),
            TEXT_MUTED,
        );
    }

    let draw_series = |hist: &VecDeque<f32>, color: Color32| {
        if hist.len() < 2 {
            return;
        }
        let max_pts = 60.0f32;
        let start_idx = max_pts - hist.len() as f32;
        let pts: Vec<Pos2> = hist
            .iter()
            .enumerate()
            .map(|(i, &val)| {
                let x = plot.left() + ((start_idx + i as f32) / (max_pts - 1.0)) * plot.width();
                pos2(x, to_y(val))
            })
            .collect();

        // Subtle vertical fill lines under curve
        for pair in pts.windows(2) {
            painter.line_segment([pair[0], pair[1]], Stroke::new(2.0_f32, color));
        }
        if let Some(&last) = pts.last() {
            painter.circle_filled(last, 3.5, color);
        }
    };

    draw_series(gpu_hist, ACCENT_COOL);
    draw_series(cpu_hist, ACCENT_NITRO);

    // Compact legend top-right inside chart
    let legend_y = rect.top() + 10.0;
    painter.circle_filled(pos2(plot.right() - 105.0, legend_y), 4.0, ACCENT_NITRO);
    painter.text(
        pos2(plot.right() - 97.0, legend_y),
        Align2::LEFT_CENTER,
        "CPU",
        FontId::monospace(10.5),
        TEXT_PRIMARY,
    );
    painter.circle_filled(pos2(plot.right() - 52.0, legend_y), 4.0, ACCENT_COOL);
    painter.text(
        pos2(plot.right() - 44.0, legend_y),
        Align2::LEFT_CENTER,
        "GPU",
        FontId::monospace(10.5),
        TEXT_PRIMARY,
    );
}

/// Paints an interactive visual 4-zone laptop keyboard preview.
pub fn paint_keyboard_preview(
    ui: &mut Ui,
    zone_colors: [Color32; 4],
    brightness: u8,
    effect_preview: Option<(u8, u8, u8, Color32)>, // (mode, speed, direction, color)
    time_sec: f64,
) {
    let width = ui.available_width().max(420.0);
    let height = 152.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();

    // Laptop keyboard deck frame
    painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(10, 12, 17));
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.2_f32, BORDER_HAIR),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(vec2(16.0, 14.0));
    let br = (brightness as f32 / 100.0).clamp(0.05, 1.0);

    // Compute live color for each of the 4 zones
    let computed_zones: [Color32; 4] = if let Some((mode, speed, dir, base)) = effect_preview {
        let spd = (speed.max(1) as f32) * 0.45;
        let t = time_sec as f32 * spd;
        std::array::from_fn(|z| {
            let zf = if dir == 2 {
                z as f32 / 4.0
            } else {
                (3 - z) as f32 / 4.0
            };
            match mode {
                0 => base.gamma_multiply(br), // Static
                1 => {
                    // Breathing
                    let pulse = 0.25 + 0.75 * ((t * 1.4).sin() * 0.5 + 0.5);
                    base.gamma_multiply(br * pulse)
                }
                2 => {
                    // Neon rainbow cycle (uniform)
                    hsv_to_rgb((t * 0.18) % 1.0, 0.92, br)
                }
                3 => {
                    // Wave rainbow across zones
                    hsv_to_rgb((t * 0.25 + zf) % 1.0, 0.92, br)
                }
                4 => {
                    // Shifting color wave
                    let wave = 0.2 + 0.8 * (((t * 1.6 + zf * TAU).sin()) * 0.5 + 0.5);
                    base.gamma_multiply(br * wave)
                }
                5 => {
                    // Zoom from center outward
                    let dist = (z as f32 - 1.5).abs() / 1.5;
                    let pulse = 0.2 + 0.8 * (((t * 1.8 - dist * 2.2).sin()) * 0.5 + 0.5);
                    base.gamma_multiply(br * pulse)
                }
                6 => {
                    // Meteor sweep
                    let head = (t * 0.9) % 4.0;
                    let d = ((z as f32) - head).abs().min(4.0 - ((z as f32) - head).abs());
                    let intensity = (1.0 - d * 0.65).clamp(0.15, 1.0);
                    base.gamma_multiply(br * intensity)
                }
                _ => {
                    // Twinkling
                    let phase = (t * 2.3 + z as f32 * 1.91).sin() * 0.5 + 0.5;
                    base.gamma_multiply(br * (0.2 + 0.8 * phase))
                }
            }
        })
    } else {
        zone_colors.map(|c| c.gamma_multiply(br))
    };

    // Draw subtle underglow strip per zone
    let zone_w = inner.width() / 4.0;
    for (z, &col) in computed_zones.iter().enumerate() {
        let zr = Rect::from_min_size(
            pos2(inner.left() + z as f32 * zone_w + 2.0, inner.top()),
            vec2(zone_w - 4.0, inner.height() - 16.0),
        );
        painter.rect_filled(zr, CornerRadius::same(6), col.gamma_multiply(0.16));
    }

    // Draw stylized 5-row keyboard keycap grid
    let rows = 5usize;
    let cols = 16usize;
    let kb_h = inner.height() - 18.0;
    let key_gap = 4.0;
    let key_w = (inner.width() - (cols as f32 - 1.0) * key_gap) / cols as f32;
    let key_h = (kb_h - (rows as f32 - 1.0) * key_gap) / rows as f32;

    for r in 0..rows {
        for c in 0..cols {
            // Merge spacebar visually on bottom row
            if r == 4 && (5..=9).contains(&c) {
                continue;
            }
            let w = if r == 4 && c == 4 {
                key_w * 6.0 + key_gap * 5.0
            } else {
                key_w
            };
            let x = inner.left() + c as f32 * (key_w + key_gap);
            let y = inner.top() + r as f32 * (key_h + key_gap);
            let kr = Rect::from_min_size(pos2(x, y), vec2(w, key_h));
            let zone_idx = ((c * 4) / cols).min(3);
            let zcol = computed_zones[zone_idx];

            // Keycap body with backlit border
            painter.rect_filled(kr, CornerRadius::same(3), Color32::from_rgb(20, 24, 33));
            painter.rect_stroke(
                kr,
                CornerRadius::same(3),
                Stroke::new(1.15_f32, zcol.gamma_multiply(0.85)),
                egui::StrokeKind::Inside,
            );
            // Tiny backlit legend dot/bar in center
            let bar = Rect::from_center_size(kr.center(), vec2((w * 0.35).min(16.0), 2.5));
            painter.rect_filled(bar, CornerRadius::same(1), zcol);
        }
    }

    // Zone labels along bottom edge
    for (z, &col) in computed_zones.iter().enumerate() {
        let cx = inner.left() + (z as f32 + 0.5) * zone_w;
        painter.text(
            pos2(cx, rect.bottom() - 10.0),
            Align2::CENTER_CENTER,
            format!("ZONE {}", z + 1),
            FontId::monospace(10.0),
            col.gamma_multiply(0.9),
        );
    }
}

/// Paints a visual temperature-vs-fan% curve graph with live current temp marker.
pub fn paint_fan_curve_graph(
    ui: &mut Ui,
    points: &[FanCurvePoint],
    current_temp: Option<f32>,
    critical_temp: u8,
    accent: Color32,
    label: &str,
) {
    let width = ui.available_width().max(220.0);
    let height = 148.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(6), BG_VOID);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_HAIR),
        egui::StrokeKind::Inside,
    );

    let plot = Rect::from_min_max(
        pos2(rect.left() + 34.0, rect.top() + 18.0),
        pos2(rect.right() - 12.0, rect.bottom() - 20.0),
    );

    let min_t = 30.0f32;
    let max_t = 100.0f32;
    let to_x = |t: f32| plot.left() + ((t - min_t) / (max_t - min_t)).clamp(0.0, 1.0) * plot.width();
    let to_y = |pct: f32| plot.bottom() - (pct / 100.0).clamp(0.0, 1.0) * plot.height();

    // Emergency 100% thermal zone highlight
    let crit_x = to_x(critical_temp as f32);
    let crit_rect = Rect::from_min_max(pos2(crit_x, plot.top()), plot.max);
    painter.rect_filled(crit_rect, CornerRadius::ZERO, ACCENT_NITRO.gamma_multiply(0.14));

    // Horizontal grid lines
    for pct in [0.0, 25.0, 50.0, 75.0, 100.0] {
        let y = to_y(pct);
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0_f32, BORDER_HAIR.gamma_multiply(0.45)),
        );
        if (pct as u32).is_multiple_of(50) {
            painter.text(
                pos2(rect.left() + 5.0, y),
                Align2::LEFT_CENTER,
                format!("{pct:.0}%"),
                FontId::monospace(9.5),
                TEXT_MUTED,
            );
        }
    }

    // X-axis temperature labels
    for deg in [40, 60, 80, 100] {
        let x = to_x(deg as f32);
        painter.text(
            pos2(x, rect.bottom() - 9.0),
            Align2::CENTER_CENTER,
            format!("{deg}°C"),
            FontId::monospace(9.5),
            TEXT_MUTED,
        );
    }

    // Plot curve polyline + control nodes
    let mut sorted = points.to_vec();
    sorted.sort_by_key(|p| p.temp_c);
    let coords: Vec<Pos2> = sorted
        .iter()
        .map(|p| pos2(to_x(p.temp_c as f32), to_y(p.fan_pct as f32)))
        .collect();

    for pair in coords.windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(2.2_f32, accent));
    }
    for pt in &coords {
        painter.circle_filled(*pt, 4.0, accent);
        painter.circle_stroke(*pt, 4.0, Stroke::new(1.0_f32, BG_VOID));
    }

    // Live current temperature vertical marker
    if let Some(t) = current_temp {
        let x = to_x(t);
        let col = temp_color(t);
        painter.line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.5_f32, col.gamma_multiply(0.85)),
        );
    }

    painter.text(
        pos2(plot.left() + 4.0, rect.top() + 9.0),
        Align2::LEFT_CENTER,
        label,
        FontId::monospace(10.5),
        TEXT_PRIMARY,
    );
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color32 {
    let h6 = (h.fract() + 1.0).fract() * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h6 as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}
