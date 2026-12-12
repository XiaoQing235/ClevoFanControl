// Live telemetry: timestamped samples, three explicitly labelled scales.
use super::*;
use clevo_fan_control::hardware::{Reading, Sample};
use std::collections::VecDeque;
pub(super) const TEMP: Color = Color::from_rgbi(22);
pub(super) const RPM: Color = Color::from_rgbi(23);
pub(super) const DUTY: Color = Color::from_rgbi(24);
pub(super) struct History {
    points: VecDeque<HistoryPoint>,
    pub(super) pending: Vec<String>,
    capacity: usize,
}
struct HistoryPoint {
    sample: Option<Sample>,
    events: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    low: f64,
    high: f64,
}
impl Scale {
    fn y(self, value: f64, top: i32, height: i32) -> i32 {
        let fraction = (value - self.low) / (self.high - self.low);
        top + height - (fraction * f64::from(height)).round() as i32
    }
}
impl History {
    pub fn new(capacity: usize) -> Self {
        Self {
            points: VecDeque::new(),
            pending: Vec::new(),
            capacity,
        }
    }
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
        while self.points.len() > capacity {
            self.points.pop_front();
        }
    }
    // Only sampling events advance history, including failures; UI snapshots do not.
    pub fn push(&mut self, sample: Option<Sample>) {
        self.points.push_back(HistoryPoint {
            sample,
            events: std::mem::take(&mut self.pending),
        });
        self.set_capacity(self.capacity);
    }
    fn metric_points(&self, ch: usize, metric: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.points
            .iter()
            .enumerate()
            .filter_map(move |(index, sample)| {
                Some((
                    index,
                    value(sample.sample.as_ref()?.channels.get(ch)?, metric)?,
                ))
            })
    }
    fn scale(&self, ch: usize, metric: usize) -> Option<Scale> {
        match metric {
            0 => {
                let mut low = 65.;
                let mut high = 80.;
                for (_, temp) in self.metric_points(ch, metric) {
                    while low > 0. && temp <= low + 5. {
                        low -= 5.;
                    }
                    while high < 125. && temp >= high - 5. {
                        high += 5.;
                    }
                }
                Some(Scale { low, high })
            }
            1 => {
                let mut values = self.metric_points(ch, metric).map(|(_, v)| v);
                let first = values.next()?;
                let (min, max) = values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let pad = ((max - min) * 0.1).max(200.);
                Some(Scale {
                    low: (((min - pad) / 100.).floor() * 100.).max(0.),
                    high: ((max + pad) / 100.).ceil() * 100.,
                })
            }
            _ => Some(Scale {
                low: 0.,
                high: 100.,
            }),
        }
    }
    fn sample_count(&self, ch: usize) -> usize {
        self.metric_points(ch, 0).count()
    }
}
fn point_x(index: usize, length: usize, capacity: usize, left: i32, width: i32) -> i32 {
    left + width
        - ((length - 1 - index) as f64 * width as f64 / (capacity - 1) as f64).round() as i32
}
fn sample_index(x: i32, length: usize, capacity: usize, left: i32, width: i32) -> Option<usize> {
    if width <= 0 || x < left || x > left + width {
        return None;
    }
    let offset =
        ((left + width - x) as f64 * (capacity - 1) as f64 / width as f64).round() as usize;
    length.checked_sub(offset + 1)
}
pub(super) fn colors(dark: bool) {
    let values = if dark {
        [0xf09c5a, 0x6ca6f0, 0x5ec79d]
    } else {
        [0xb85200, 0x1e58d6, 0x007a52]
    };
    for (color, value) in [TEMP, RPM, DUTY].into_iter().zip(values) {
        let (r, g, b) = Color::from_hex(value).to_rgb();
        app::set_color(color, r, g, b);
    }
}
fn hover_card(w: &Frame, x: i32, y: i32, rows: &[(Color, String)]) {
    let text_size = UI_TEXT_SIZE.get().clamp(11, 16);
    draw::set_font(Font::Helvetica, text_size);
    let line_height = text_size + 5;
    let max_text_w = rows
        .iter()
        .map(|(_, text)| draw::measure(text, false).0)
        .max()
        .unwrap_or(0);
    let dot = 7;
    let width = max_text_w + dot + 26;
    let height = rows.len() as i32 * line_height + 12;
    let (x, y) = hover_position(w, x, y, width, height);
    draw::push_clip(w.x(), w.y(), w.w(), w.h());
    control_frame(x, y, width, height, SURFACE);
    for (idx, (color, text)) in rows.iter().enumerate() {
        let row_y = y + 6 + idx as i32 * line_height;
        draw::set_draw_color(*color);
        draw::draw_pie(x + 9, row_y + (line_height - dot) / 2, dot, dot, 0., 360.);
        draw::set_draw_color(INK);
        draw::draw_text2(
            text,
            x + 9 + dot + 7,
            row_y,
            max_text_w + 4,
            line_height,
            Align::Left | Align::Inside,
        );
    }
    draw::pop_clip();
}
pub(super) fn chart(channel: Rc<Cell<usize>>, history: Rc<RefCell<History>>) -> Frame {
    let mut frame = Frame::default();
    let hover = Rc::new(Cell::new(None::<(i32, i32)>));
    let draw_hover = hover.clone();
    frame.draw(move |w| {
        let ch = channel.get();
        draw::push_clip(w.x(), w.y(), w.w(), w.h());
        draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), PAPER);
        let history = history.borrow();
        let text_size = UI_TEXT_SIZE.get().clamp(11, 14);
        draw::set_font(Font::Helvetica, text_size);
        let latest = history
            .points
            .back()
            .and_then(|s| s.sample.as_ref())
            .and_then(|s| s.channels.get(ch));
        let metrics = [
            (0, TEMP, "温度", "°C"),
            (1, RPM, "转速", "RPM"),
            (2, DUTY, "实际占空比", "%"),
        ]
        .map(|(id, color, name, unit)| (id, color, name, unit, history.scale(ch, id)));
        let labels: Vec<_> = metrics
            .iter()
            .filter_map(|&(metric, color, _, unit, scale)| {
                let value = value(latest?, metric)?;
                Some((color, scale?, value, format!("{value:.0} {unit}")))
            })
            .collect();
        let label_width = labels
            .iter()
            .map(|(_, _, _, text)| draw::measure(text, false).0)
            .chain([draw::measure("12000 RPM", false).0])
            .max()
            .unwrap_or(0);
        let left = w.x() + 12;
        let top = w.y() + 30;
        let legend_width = w.w() - 24;
        let width = legend_width - label_width - 14;
        let height = w.h() - 56;
        if width <= 0 || height <= 0 {
            draw::pop_clip();
            return;
        }
        draw::set_font(Font::Helvetica, (text_size - 1).max(11));
        for (index, color, name, unit, scale) in metrics {
            let text = match scale {
                Some(Scale { low, high }) => format!("{name} {low}–{high} {unit}"),
                None => format!("{name} — {unit}"),
            };
            let text_w = draw::measure(&text, false).0;
            let item_width = 15 + text_w;
            let legend_x = left + (legend_width - item_width) * index as i32 / 2;
            draw::set_draw_color(color);
            draw::draw_rect_fill(legend_x, w.y() + 14, 10, 2, color);
            draw::draw_text2(
                &text,
                legend_x + 15,
                w.y() + 4,
                text_w + 4,
                22,
                Align::Left | Align::Inside,
            );
        }
        draw::set_draw_color(Color::color_average(GRID, PAPER, 0.70));
        for i in 0..=4 {
            let y = top + height * i / 4;
            draw::draw_line(left, y, left + width, y);
        }
        for i in 0..=6 {
            let x = left + width * i / 6;
            draw::draw_line(x, top, x, top + height);
        }
        draw::set_font(Font::Helvetica, (text_size - 1).max(11));
        draw::set_draw_color(MUTED);
        draw::draw_text2(
            &format!("最近 {} 点", history.capacity),
            left,
            top + height + 5,
            110,
            18,
            Align::Left | Align::Inside,
        );
        draw::draw_text2(
            "最新",
            left + width - 65,
            top + height + 5,
            65,
            18,
            Align::Right | Align::Inside,
        );
        draw::push_clip(left, top, width + 1, height + 1);
        for (metric, color, _, _, scale) in metrics {
            let Some(scale) = scale else { continue };
            draw::set_draw_color(color);
            let mut previous: Option<(usize, i32, i32)> = None;
            for (index, value) in history.metric_points(ch, metric) {
                let x = point_x(index, history.points.len(), history.capacity, left, width);
                let y = scale.y(value, top, height);
                if let Some((previous_index, px, py)) = previous
                    && index == previous_index + 1
                {
                    draw::set_line_style(draw::LineStyle::Solid, 1);
                    draw::draw_line(px, py, x, y);
                } else {
                    draw::draw_rect_fill(x - 1, y - 1, 3, 3, color);
                }
                draw::draw_point(x, y);
                previous = Some((index, x, y));
            }
        }
        draw::set_line_style(draw::LineStyle::Solid, 0);
        draw::pop_clip();
        // Keep nearby values readable while clamping strictly inside the plot vertical span.
        let label_height = (draw::height() + 2).max(14);
        let half_h = label_height / 2;
        let min_y = top + half_h;
        let max_y = (top + height - half_h).max(min_y);
        let mut labels: Vec<_> = labels
            .into_iter()
            .map(|(color, scale, value, text)| {
                let y = scale.y(value, top, height);
                (color, text, y, y.clamp(min_y, max_y))
            })
            .collect();
        labels.sort_by_key(|label| label.3);
        for i in 1..labels.len() {
            labels[i].3 = labels[i].3.max(labels[i - 1].3 + label_height);
        }
        if let Some(last) = labels.last_mut() {
            last.3 = last.3.min(max_y);
        }
        for i in (0..labels.len().saturating_sub(1)).rev() {
            labels[i].3 = labels[i].3.min(labels[i + 1].3 - label_height);
        }
        for (color, text, endpoint_y, label_y) in labels {
            draw::set_draw_color(color);
            draw::draw_line(left + width, endpoint_y, left + width + 10, label_y);
            draw::draw_text2(
                &text,
                left + width + 14,
                label_y - half_h,
                label_width,
                label_height,
                Align::Left | Align::Inside,
            );
        }
        for (i, point) in history.points.iter().enumerate() {
            if !point.events.is_empty() {
                let x = point_x(i, history.points.len(), history.capacity, left, width);
                draw::set_draw_color(ACCENT);
                draw::draw_polygon(x - 3, top, x + 3, top, x, top + 6);
            }
        }
        let sample_count = history.sample_count(ch);
        if sample_count < 2 {
            draw::set_draw_color(MUTED);
            let status = if sample_count == 0 {
                "等待采样…"
            } else {
                "样本不足 · 等待更多采样"
            };
            draw::draw_text2(status, left, top, width, height, Align::Center);
        }
        if let Some((mx, my)) = draw_hover.get() {
            let (mx, my) = (w.x() + mx, w.y() + my);
            if (top..=top + height).contains(&my) && (left..=left + width).contains(&mx) {
                let index = sample_index(mx, history.points.len(), history.capacity, left, width);
                if my <= top + 14
                    && let Some(point) = index.and_then(|i| history.points.get(i))
                    && !point.events.is_empty()
                {
                    hover_box(w, mx, my, &point.events.join("\n"));
                    draw::pop_clip();
                    return;
                }
                let reading = index
                    .and_then(|i| history.points[i].sample.as_ref())
                    .and_then(|s| s.channels.get(ch));
                let x = index
                    .map(|i| point_x(i, history.points.len(), history.capacity, left, width))
                    .unwrap_or(mx);
                draw::set_draw_color(MUTED);
                draw::set_line_style(draw::LineStyle::Dash, 1);
                draw::draw_line(x, top, x, top + height);
                draw::draw_line(left, my, left + width, my);
                draw::set_line_style(draw::LineStyle::Solid, 0);
                if let Some(reading) = reading {
                    for (metric, color, _, _, scale) in metrics {
                        if let (Some(scale), Some(value)) = (scale, value(reading, metric)) {
                            let y = scale.y(value, top, height);
                            if (top..=top + height).contains(&y) {
                                draw::set_draw_color(color);
                                draw::draw_pie(x - 3, y - 3, 6, 6, 0., 360.);
                            }
                        }
                    }
                }
                let rows = match reading {
                    Some(r) => vec![
                        (TEMP, format!("{} °C", r.temperature)),
                        (
                            RPM,
                            format!(
                                "{} RPM",
                                r.rpm.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
                            ),
                        ),
                        (DUTY, format!("{} %", r.duty)),
                    ],
                    None => vec![
                        (TEMP, "— °C".into()),
                        (RPM, "— RPM".into()),
                        (DUTY, "— %".into()),
                    ],
                };
                hover_card(w, mx, my, &rows);
            }
        }
        draw::pop_clip();
    });
    frame.handle(move |w, event| match event {
        Event::Enter | Event::Move | Event::Drag => {
            hover.set(Some((app::event_x() - w.x(), app::event_y() - w.y())));
            w.redraw();
            true
        }
        Event::Leave | Event::Hide => {
            hover.set(None);
            w.redraw();
            true
        }
        _ => false,
    });
    frame
}
fn value(r: &Reading, metric: usize) -> Option<f64> {
    match metric {
        0 => Some(r.temperature as f64),
        1 => r.rpm.map(|v| v as f64),
        _ => Some(r.duty as f64),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_follow_the_visible_channel_and_release_old_extremes() {
        let mut history = History::new(3);
        let sample = |rpm| {
            Some(Sample {
                at: Instant::now(),
                channels: vec![
                    Reading {
                        temperature: 62,
                        duty: 40,
                        rpm,
                    },
                    Reading {
                        temperature: 125,
                        duty: 100,
                        rpm: Some(0),
                    },
                ],
            })
        };
        history.push(sample(None));
        assert_eq!(history.scale(0, 1), None);
        history.push(sample(Some(7200)));
        history.push(sample(Some(3170)));
        let wide = history.scale(0, 1).unwrap();
        assert!(wide.low > 0. && wide.low < 3170. && wide.high > 7200.);
        history.push(None);
        history.push(sample(Some(3230)));
        let narrow = history.scale(0, 1).unwrap();
        assert!(narrow.low > wide.low && narrow.high < wide.high);
        assert!(narrow.low <= 3170. && narrow.high >= 3230.);
        assert_eq!(narrow.y(narrow.high, 25, 100), 25);
        assert_eq!(narrow.y(narrow.low, 25, 100), 125);
        assert_eq!(history.scale(1, 1).unwrap().low, 0.);
        assert_eq!(history.scale(1, 0).unwrap().high, 125.);
        assert_eq!(history.scale(0, 2), history.scale(1, 2));
    }

    #[test]
    fn temperature_expands_in_five_degree_steps_for_all_visible_samples() {
        let mut history = History::new(3);
        let duty = Some(Scale {
            low: 0.,
            high: 100.,
        });
        assert_eq!(history.scale(0, 2), duty);
        assert_eq!(
            history.scale(0, 0),
            Some(Scale {
                low: 65.,
                high: 80.
            })
        );
        for (temperature, low, high) in [
            (71, 65., 80.),
            (74, 65., 80.),
            (70, 60., 80.),
            (75, 60., 85.),
            (56, 50., 85.),
            (86, 50., 95.),
            (72, 50., 95.),
            (72, 65., 95.),
            (72, 65., 80.),
        ] {
            history.push(Some(Sample {
                at: Instant::now(),
                channels: vec![Reading {
                    temperature,
                    duty: 40,
                    rpm: None,
                }],
            }));
            assert_eq!(history.scale(0, 0), Some(Scale { low, high }));
            assert_eq!(history.scale(0, 2), duty);
        }
    }
    #[test]
    fn hover_selects_nearest_sample_without_filling_missing_history() {
        assert_eq!(sample_index(910, 5, 10, 10, 900), Some(4));
        assert_eq!(sample_index(510, 5, 10, 10, 900), Some(0));
        assert_eq!(sample_index(559, 5, 10, 10, 900), Some(0));
        assert_eq!(sample_index(561, 5, 10, 10, 900), Some(1));
        assert_eq!(sample_index(410, 5, 10, 10, 900), None);
        assert_eq!(sample_index(910, 0, 10, 10, 900), None);
        assert_eq!(sample_index(911, 5, 10, 10, 900), None);
        assert_eq!(sample_index(9, 5, 10, 10, 900), None);
        for i in 0..20 {
            let x = point_x(i, 20, 20, 12, 387);
            assert_eq!(sample_index(x, 20, 20, 12, 387), Some(i));
        }
    }
    #[test]
    fn control_events_follow_the_next_sample_and_expire_with_it() {
        let mut history = History::new(2);
        history.pending.push("切换预设".into());
        history.pending.push("强制冷却启动".into());
        history.push(None);
        history.push(None);
        assert_eq!(history.points[0].events, ["切换预设", "强制冷却启动"]);
        assert!(history.points[1].events.is_empty());
        history.set_capacity(1);
        assert!(history.points[0].events.is_empty());
    }
    #[test]
    fn failed_samples_occupy_positions_without_counting_as_data() {
        let s = Sample {
            at: Instant::now(),
            channels: vec![Reading {
                temperature: 65,
                duty: 40,
                rpm: Some(2000),
            }],
        };
        let mut h = History::new(10);
        assert_eq!(h.sample_count(0), 0);
        h.push(Some(s.clone()));
        h.push(None);
        assert_eq!(h.sample_count(0), 1);
        h.push(None);
        let mut no_rpm = s.clone();
        no_rpm.channels[0].rpm = None;
        h.push(Some(no_rpm));
        h.push(Some(s.clone()));
        assert_eq!(h.points.len(), 5);
        assert_eq!(h.sample_count(0), 3);
        assert_eq!(h.sample_count(1), 0);
        assert_eq!(
            h.metric_points(0, 0).map(|(i, _)| i).collect::<Vec<_>>(),
            vec![0, 3, 4]
        );
        assert_eq!(
            h.metric_points(0, 1).map(|(i, _)| i).collect::<Vec<_>>(),
            vec![0, 4]
        );
        assert_eq!(point_x(0, 1, 10, 10, 900), 910);
        assert_eq!(point_x(0, 5, 10, 10, 900), 510);
        h.set_capacity(20);
        for _ in 0..20 {
            h.push(None);
        }
        assert_eq!(h.points.len(), 20);
        assert_eq!(h.metric_points(0, 0).count(), 0);
        h.set_capacity(10);
        h.push(Some(s));
        assert_eq!(h.points.len(), 10);
        assert_eq!(h.metric_points(0, 0).next().unwrap().0, 9);
    }
}
