use crate::db::fmt_rounded;
use crate::wrapped::{CategoryStat, PeriodBucketStat};
use chrono::{Datelike, Duration, NaiveDate};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Compute the Monday starting a `weeks`-column activity heatmap ending on `end_date`.
pub fn heatmap_start_date(end_date: NaiveDate, weeks: usize) -> NaiveDate {
    let weeks = weeks.max(4);
    // Align Monday-top columns ending on `end_date`'s week
    let end_weekday = end_date.weekday().num_days_from_monday() as i64; // Mon=0 .. Sun=6
    let last_monday = end_date - Duration::days(end_weekday);
    last_monday - Duration::days(((weeks - 1) * 7) as i64)
}

/// Render a GitHub-style `weeks`-column (7 rows) SVG activity heatmap in Kanagawa Dragon colors.
pub fn render_activity_heatmap_svg(
    daily_points: &HashMap<String, f64>,
    goal_met_dates: &HashSet<String>,
    adjusted_dates: &HashSet<String>,
    win_dates: &HashSet<String>,
    end_date: NaiveDate,
    weeks: usize,
    daily_goal_points: f64,
) -> String {
    let weeks = weeks.max(4);
    let start_monday = heatmap_start_date(end_date, weeks);

    let cell = 13i32;
    let gap = 3i32;
    let step = cell + gap;
    let left_pad = 28i32;
    let top_pad = 18i32;
    let width = left_pad + (weeks as i32) * step + 4;
    let height = top_pad + 7 * step + 4;

    let mut svg = String::with_capacity(4096);
    let _ = write!(
        svg,
        "<svg viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\" role=\"img\" aria-label=\"{weeks}-week activity heatmap\" style=\"max-width:100%;height:auto;display:block;\">"
    );

    // Day-of-week labels (Mon, Wed, Fri)
    for (row, label) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
        let y = top_pad + row * step + 10;
        let _ = write!(
            svg,
            "<text x=\"0\" y=\"{y}\" fill=\"#a6a69c\" font-family=\"Inconsolata, monospace\" font-size=\"9\">{label}</text>"
        );
    }

    let mut prev_month = 0u32;
    for w in 0..weeks {
        let col_monday = start_monday + Duration::days((w * 7) as i64);
        if col_monday.month() != prev_month {
            prev_month = col_monday.month();
            let x = left_pad + (w as i32) * step;
            let mon_label = col_monday.format("%b");
            let _ = write!(
                svg,
                "<text x=\"{x}\" y=\"11\" fill=\"#a6a69c\" font-family=\"Inconsolata, monospace\" font-size=\"9\">{mon_label}</text>"
            );
        }

        for d in 0..7 {
            let cur = col_monday + Duration::days(d);
            if cur > end_date {
                continue;
            }
            let ymd = cur.format("%Y-%m-%d").to_string();
            let pts = daily_points.get(&ymd).copied().unwrap_or(0.0);
            let is_win = win_dates.contains(&ymd);
            let is_goal = goal_met_dates.contains(&ymd) || pts >= daily_goal_points;
            let is_adjusted = !is_goal && adjusted_dates.contains(&ymd);

            let fill = if is_goal {
                "#87a987"
            } else if is_adjusted {
                "#4a6452"
            } else if pts >= daily_goal_points * 0.5 {
                "#c4b28a"
            } else if pts > 0.0 {
                "#544d3c"
            } else {
                "#1d1c19"
            };
            let stroke = if is_win {
                "#e6c384"
            } else if is_adjusted {
                "#87a987"
            } else {
                "#282727"
            };
            let sw = if is_win { "1.5" } else { "1" };

            let x = left_pad + (w as i32) * step;
            let y = top_pad + (d as i32) * step;
            let adj_note = if is_adjusted {
                " (Streak adjusted)"
            } else {
                ""
            };
            let win_note = if is_win { " (Day Win)" } else { "" };
            let _ = write!(
                svg,
                "<rect x=\"{x}\" y=\"{y}\" width=\"{cell}\" height=\"{cell}\" rx=\"2.5\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"><title>{ymd}: {} pts{adj_note}{win_note}</title></rect>",
                fmt_rounded(pts)
            );
        }
    }

    svg.push_str("</svg>");
    svg
}

/// Render a compact `180x44` inline SVG sparkline for max-rep progression.
pub fn render_sparkline_svg(points: &[(String, f64)]) -> String {
    let w = 180.0_f64;
    let h = 44.0_f64;
    let pad = 5.0_f64;

    if points.is_empty() {
        return "<svg viewBox=\"0 0 180 44\" width=\"180\" height=\"44\" style=\"max-width:100%;height:auto;display:block;\"><line x1=\"4\" y1=\"22\" x2=\"176\" y2=\"22\" stroke=\"#282727\" stroke-dasharray=\"3 3\"/></svg>".to_string();
    }

    if points.len() == 1 {
        let (_, val) = &points[0];
        return format!(
            "<svg viewBox=\"0 0 180 44\" width=\"180\" height=\"44\" style=\"max-width:100%;height:auto;display:block;\"><line x1=\"6\" y1=\"22\" x2=\"174\" y2=\"22\" stroke=\"#c4b28a\" stroke-width=\"1.8\"/><circle cx=\"174\" cy=\"22\" r=\"3.2\" fill=\"#c4b28a\"><title>{}: {}</title></circle></svg>",
            points[0].0,
            fmt_rounded(*val)
        );
    }

    let min_v = points.iter().map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
    let max_v = points
        .iter()
        .map(|(_, v)| *v)
        .fold(f64::NEG_INFINITY, f64::max);
    let span = (max_v - min_v).max(1.0);

    let n = points.len();
    let mut coords: Vec<(f64, f64)> = Vec::with_capacity(n);
    for (i, (_, val)) in points.iter().enumerate() {
        let x = pad + (i as f64 / ((n - 1) as f64)) * (w - 2.0 * pad);
        let y = (h - pad) - ((*val - min_v) / span) * (h - 2.0 * pad);
        coords.push((x, y));
    }

    let poly_pts: String = coords
        .iter()
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");

    let first_val = points.first().map(|p| p.1).unwrap_or(0.0);
    let last_val = points.last().map(|p| p.1).unwrap_or(0.0);
    let stroke = if last_val > first_val {
        "#87a987"
    } else if last_val < first_val {
        "#c4746e"
    } else {
        "#c4b28a"
    };
    let (lx, ly) = coords.last().copied().unwrap_or((w - pad, h / 2.0));

    let mut svg = String::with_capacity(512);
    let _ = write!(
        svg,
        "<svg viewBox=\"0 0 180 44\" width=\"180\" height=\"44\" style=\"max-width:100%;height:auto;display:block;\">"
    );
    let _ = write!(
        svg,
        "<polyline fill=\"none\" stroke=\"{stroke}\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" points=\"{poly_pts}\"/>"
    );
    let _ = write!(
        svg,
        "<circle cx=\"{lx:.1}\" cy=\"{ly:.1}\" r=\"3.2\" fill=\"{stroke}\"><title>{}: {}</title></circle>",
        points.last().map(|p| p.0.as_str()).unwrap_or(""),
        fmt_rounded(last_val)
    );
    svg.push_str("</svg>");
    svg
}

fn escape_svg_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render a vertical bar chart of period points (monthly or weekly buckets) for Wrapped Slide 3.
#[allow(dead_code)]
pub fn render_wrapped_period_bars_svg(buckets: &[PeriodBucketStat]) -> String {
    let w = 360.0_f64;
    let h = 124.0_f64;
    if buckets.is_empty() {
        return "<svg viewBox=\"0 0 360 124\" width=\"360\" height=\"124\" role=\"img\" aria-label=\"Period activity chart\" style=\"max-width:100%;height:auto;display:block;\"></svg>".to_string();
    }

    let max_pts = buckets
        .iter()
        .map(|b| b.points)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let pad_x = 12.0_f64;
    let top_pad = 16.0_f64;
    let bottom_pad = 24.0_f64;
    let chart_h = h - top_pad - bottom_pad;
    let n = buckets.len();
    let slot = (w - 2.0 * pad_x) / (n as f64);
    let bar_w = (slot * 0.64).clamp(4.0, 26.0);
    let label_step = if n > 12 {
        n.div_ceil(6)
    } else if n > 8 {
        2
    } else {
        1
    };

    let mut svg = String::with_capacity(2048);
    let _ = write!(
        svg,
        "<svg viewBox=\"0 0 360 124\" width=\"360\" height=\"124\" role=\"img\" aria-label=\"Points over period\" style=\"max-width:100%;height:auto;display:block;\">"
    );
    let baseline_y = top_pad + chart_h;
    let _ = write!(
        svg,
        "<line x1=\"{pad_x:.1}\" y1=\"{baseline_y:.1}\" x2=\"{:.1}\" y2=\"{baseline_y:.1}\" stroke=\"#282727\" stroke-width=\"1\"/>",
        w - pad_x
    );

    for (i, b) in buckets.iter().enumerate() {
        let ratio = (b.points / max_pts).clamp(0.0, 1.0);
        let bh = if b.points > 0.0 {
            (ratio * chart_h).max(4.0)
        } else {
            2.0
        };
        let cx = pad_x + (i as f64 + 0.5) * slot;
        let x = cx - bar_w / 2.0;
        let y = baseline_y - bh;
        let is_peak = b.points > 0.0 && (b.points - max_pts).abs() < 1e-6;
        let fill = if is_peak {
            "#c4b28a"
        } else if b.points > 0.0 {
            "#87a987"
        } else {
            "#282727"
        };
        let lbl = escape_svg_text(&b.label);
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bar_w:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"{fill}\"><title>{lbl}: {} pts ({} goals)</title></rect>",
            fmt_rounded(b.points),
            b.goal_days
        );
        if i % label_step == 0 || i == n - 1 {
            let _ = write!(
                svg,
                "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"#a6a69c\" font-family=\"Inconsolata, monospace\" font-size=\"9\">{lbl}</text>",
                h - 6.0
            );
        }
    }

    svg.push_str("</svg>");
    svg
}

/// Render horizontal category balance bars (Push / Pull / Legs / Core) for Wrapped Slide 5.
#[allow(dead_code)]
pub fn render_wrapped_category_bars_svg(categories: &[CategoryStat]) -> String {
    let w = 360.0_f64;
    let row_h = 30.0_f64;
    let h = (categories.len().max(1) as f64) * row_h + 8.0;
    let bar_x = 64.0_f64;
    let bar_max_w = 216.0_f64;

    let mut svg = String::with_capacity(1024);
    let _ = write!(
        svg,
        "<svg viewBox=\"0 0 {w:.0} {h:.0}\" width=\"{w:.0}\" height=\"{h:.0}\" role=\"img\" aria-label=\"Movement category breakdown\" style=\"max-width:100%;height:auto;display:block;\">"
    );

    for (i, c) in categories.iter().enumerate() {
        let y = 8.0 + (i as f64) * row_h;
        let fill = match c.key.as_str() {
            "push" => "#c4b28a",
            "pull" => "#7e9cd8",
            "legs" => "#87a987",
            "core" => "#8992a7",
            _ => "#a6a69c",
        };
        let bw = if c.pct > 0.0 {
            ((c.pct / 100.0) * bar_max_w).clamp(4.0, bar_max_w)
        } else {
            0.0
        };
        let name = escape_svg_text(&c.name);
        let _ = write!(
            svg,
            "<text x=\"0\" y=\"{:.1}\" fill=\"#c5c9c5\" font-family=\"Alegreya Sans, sans-serif\" font-size=\"12\" font-weight=\"500\">{name}</text>",
            y + 13.0
        );
        let _ = write!(
            svg,
            "<rect x=\"{bar_x:.1}\" y=\"{:.1}\" width=\"{bar_max_w:.1}\" height=\"12\" rx=\"6\" fill=\"#1d1c19\" stroke=\"#282727\" stroke-width=\"1\"/>",
            y + 3.0
        );
        if bw > 0.0 {
            let _ = write!(
                svg,
                "<rect x=\"{bar_x:.1}\" y=\"{:.1}\" width=\"{bw:.1}\" height=\"12\" rx=\"6\" fill=\"{fill}\"><title>{name}: {}% ({} pts)</title></rect>",
                y + 3.0,
                fmt_rounded(c.pct),
                fmt_rounded(c.points)
            );
        }
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"#a6a69c\" font-family=\"Inconsolata, monospace\" font-size=\"11\">{}%</text>",
            w - 2.0,
            y + 13.0,
            fmt_rounded(c.pct)
        );
    }

    svg.push_str("</svg>");
    svg
}

/// Render a 24-hour Europe/Berlin activity histogram with a 21:30 cutoff marker for Wrapped Slide 8.
#[allow(dead_code)]
pub fn render_wrapped_hourly_histogram_svg(hourly_counts: &[usize]) -> String {
    let w = 360.0_f64;
    let h = 112.0_f64;
    let pad_x = 12.0_f64;
    let top_pad = 16.0_f64;
    let bottom_pad = 22.0_f64;
    let chart_h = h - top_pad - bottom_pad;
    let baseline_y = top_pad + chart_h;
    let slot = (w - 2.0 * pad_x) / 24.0;
    let bar_w = (slot * 0.72).max(4.0);
    let max_c = hourly_counts.iter().copied().max().unwrap_or(0).max(1) as f64;

    let mut svg = String::with_capacity(2048);
    let _ = write!(
        svg,
        "<svg viewBox=\"0 0 360 112\" width=\"360\" height=\"112\" role=\"img\" aria-label=\"24-hour workout clock (Europe/Berlin)\" style=\"max-width:100%;height:auto;display:block;\">"
    );
    let _ = write!(
        svg,
        "<line x1=\"{pad_x:.1}\" y1=\"{baseline_y:.1}\" x2=\"{:.1}\" y2=\"{baseline_y:.1}\" stroke=\"#282727\" stroke-width=\"1\"/>",
        w - pad_x
    );

    // 21:30 daily win cutoff dashed marker
    let cutoff_x = pad_x + 21.5 * slot;
    let _ = write!(
        svg,
        "<line x1=\"{cutoff_x:.1}\" y1=\"{top_pad:.1}\" x2=\"{cutoff_x:.1}\" y2=\"{baseline_y:.1}\" stroke=\"#c4746e\" stroke-width=\"1\" stroke-dasharray=\"3 2\" opacity=\"0.75\"/>"
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"11\" text-anchor=\"end\" fill=\"#c4746e\" font-family=\"Inconsolata, monospace\" font-size=\"8.5\">21:30 cutoff</text>",
        cutoff_x - 2.0
    );

    for hr in 0..24usize {
        let count = hourly_counts.get(hr).copied().unwrap_or(0);
        let bh = if count > 0 {
            ((count as f64 / max_c) * chart_h).max(4.0)
        } else {
            2.0
        };
        let cx = pad_x + (hr as f64 + 0.5) * slot;
        let x = cx - bar_w / 2.0;
        let y = baseline_y - bh;
        let is_peak = count > 0 && (count as f64 - max_c).abs() < 1e-6;
        let fill = if is_peak {
            "#c4b28a"
        } else if count == 0 {
            "#282727"
        } else if hr >= 20 || hr <= 2 {
            "#8992a7"
        } else {
            "#87a987"
        };
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bar_w:.1}\" height=\"{bh:.1}\" rx=\"2\" fill=\"{fill}\"><title>{hr:02}:00–{:02}:00: {count} logs</title></rect>",
            (hr + 1) % 24
        );
    }

    for (hr, label) in [
        (0, "00h"),
        (6, "06h"),
        (12, "12h"),
        (18, "18h"),
        (23, "23h"),
    ] {
        let cx = pad_x + (hr as f64 + 0.5) * slot;
        let _ = write!(
            svg,
            "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"#a6a69c\" font-family=\"Inconsolata, monospace\" font-size=\"9\">{label}</text>",
            h - 5.0
        );
    }

    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_heatmap_start_date_aligns_to_monday() {
        // 2026-12-17 is Thursday -> last Monday is 2026-12-14 -> 15 weeks earlier is 2026-08-31
        let end = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let start = heatmap_start_date(end, 16);
        assert_eq!(start, NaiveDate::from_ymd_opt(2026, 8, 31).unwrap());
        assert_eq!(start.weekday(), chrono::Weekday::Mon);

        // Monday end date and minimum 4-week clamp
        let mon = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        assert_eq!(
            heatmap_start_date(mon, 1),
            NaiveDate::from_ymd_opt(2026, 11, 23).unwrap()
        );

        // Sunday end date still starts on Monday of 3 weeks prior for weeks=4
        let sun = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        assert_eq!(
            heatmap_start_date(sun, 4),
            NaiveDate::from_ymd_opt(2026, 11, 23).unwrap()
        );
    }

    #[test]
    fn test_render_activity_heatmap_svg_colors_wins_and_cutoff() {
        let end = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap(); // Thursday
        let daily_points = HashMap::from([
            ("2026-12-14".to_string(), 620.0), // >= 500 goal -> green (#87a987) + win
            ("2026-12-15".to_string(), 300.0), // >= 250 half -> gold (#c4b28a)
            ("2026-12-16".to_string(), 80.0),  // > 0 -> muted (#544d3c)
            ("2026-12-13".to_string(), 200.0), // < 500 but streak-adjusted -> sage (#4a6452)
            ("2026-12-18".to_string(), 999.0), // future date after end_date -> excluded
        ]);
        let goal_met_dates = HashSet::from(["2026-12-14".to_string()]);
        let adjusted_dates = HashSet::from(["2026-12-13".to_string()]);
        let win_dates = HashSet::from(["2026-12-14".to_string()]);

        let svg = render_activity_heatmap_svg(
            &daily_points,
            &goal_met_dates,
            &adjusted_dates,
            &win_dates,
            end,
            4,
            500.0,
        );
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("2026-12-14: 620 pts (Day Win)"));
        assert!(svg.contains("2026-12-13: 200 pts (Streak adjusted)"));
        assert!(svg.contains("fill=\"#87a987\" stroke=\"#e6c384\""));
        assert!(svg.contains("fill=\"#4a6452\" stroke=\"#87a987\""));
        assert!(svg.contains("fill=\"#c4b28a\""));
        assert!(svg.contains("fill=\"#544d3c\""));
        assert!(svg.contains("fill=\"#1d1c19\""));
        assert!(!svg.contains("2026-12-18"));
    }

    #[test]
    fn test_render_sparkline_svg_cases() {
        // Empty renders dashed placeholder
        let empty = render_sparkline_svg(&[]);
        assert!(empty.contains("stroke-dasharray=\"3 3\""));

        // Single point renders flat line and circle with tooltip
        let single = render_sparkline_svg(&[("2026-12-16".to_string(), 42.0)]);
        assert!(single.contains("<circle"));
        assert!(single.contains("2026-12-16: 42"));

        // Rising trend -> green
        let rising = render_sparkline_svg(&[
            ("2026-12-01".to_string(), 30.0),
            ("2026-12-16".to_string(), 45.0),
        ]);
        assert!(rising.contains("stroke=\"#87a987\""));
        assert!(rising.contains("<polyline"));

        // Falling trend -> red
        let falling = render_sparkline_svg(&[
            ("2026-12-01".to_string(), 45.0),
            ("2026-12-16".to_string(), 30.0),
        ]);
        assert!(falling.contains("stroke=\"#c4746e\""));

        // Flat trend (zero span) -> gold and no NaN coordinates
        let flat = render_sparkline_svg(&[
            ("2026-12-01".to_string(), 40.0),
            ("2026-12-16".to_string(), 40.0),
        ]);
        assert!(flat.contains("stroke=\"#c4b28a\""));
        assert!(!flat.contains("NaN"));
    }

    #[test]
    fn test_render_wrapped_svgs_valid_and_safe() {
        let buckets = vec![
            PeriodBucketStat {
                label: "Jan".to_string(),
                points: 4200.0,
                goal_days: 8,
            },
            PeriodBucketStat {
                label: "Feb".to_string(),
                points: 9100.0,
                goal_days: 15,
            },
            PeriodBucketStat {
                label: "Mar".to_string(),
                points: 0.0,
                goal_days: 0,
            },
        ];
        let period_svg = render_wrapped_period_bars_svg(&buckets);
        assert!(period_svg.starts_with("<svg "));
        assert!(period_svg.ends_with("</svg>"));
        assert!(period_svg.contains("Feb: 9100 pts (15 goals)"));
        assert!(period_svg.contains("fill=\"#c4b28a\""));
        assert!(!period_svg.contains("NaN"));

        let cats = vec![
            CategoryStat {
                name: "Push".to_string(),
                key: "push".to_string(),
                points: 5000.0,
                pct: 50.0,
            },
            CategoryStat {
                name: "Pull".to_string(),
                key: "pull".to_string(),
                points: 5000.0,
                pct: 50.0,
            },
        ];
        let cat_svg = render_wrapped_category_bars_svg(&cats);
        assert!(cat_svg.contains("Push: 50% (5000 pts)"));
        assert!(cat_svg.contains("fill=\"#7e9cd8\""));

        let mut hours = vec![0usize; 24];
        hours[20] = 12;
        hours[7] = 4;
        let hour_svg = render_wrapped_hourly_histogram_svg(&hours);
        assert!(hour_svg.contains("21:30 cutoff"));
        assert!(hour_svg.contains("20:00–21:00: 12 logs"));
        assert!(hour_svg.contains("fill=\"#c4b28a\""));
    }
}
