mod dialogs;
mod history;
mod placement;
// Hallmark: charcoal channel panels with continuous telemetry and fixed action bars.
use clevo_fan_control::{
    config::{self, ControlConfig, Point, PowerSource, Preset, Settings, Theme},
    control::linear,
    platform::{self, NativeEvent, Tray},
    worker::{Command, Event as WorkerEvent, Snapshot, Worker},
};
use fltk::{
    app,
    browser::HoldBrowser,
    button::{Button, CheckButton},
    dialog, draw,
    enums::{Align, Color, Cursor, Event, Font, FrameType, Key, LabelType, Shortcut},
    frame::Frame,
    group::{Flex, Group, Scroll, ScrollType},
    input::Input,
    menu::{Choice, MenuButton, MenuFlag},
    misc::Spinner,
    prelude::*,
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
// Indexed colors let existing widgets and custom canvases change together.
const PAPER: Color = Color::from_rgbi(16);
const SURFACE: Color = Color::from_rgbi(17);
const INK: Color = Color::from_rgbi(18);
const MUTED: Color = Color::from_rgbi(19);
const GRID: Color = Color::from_rgbi(20);
const ACCENT: Color = Color::from_rgbi(21);
const BORDER: Color = Color::from_rgbi(25);
const DRAFT: Color = Color::from_rgbi(26);
const FOCUS: Color = Color::from_rgbi(27);
const BTN_SURFACE: Color = Color::from_rgbi(28);
thread_local! {
    static LAST_APPEARANCE_CHECK: Cell<Option<Instant>> = const { Cell::new(None) };
    static UI_TEXT_SIZE: Cell<i32> = const { Cell::new(13) };
    static THEME: Cell<Theme> = const { Cell::new(Theme::System) };
    static FONT_FAMILY: RefCell<Option<String>> = const { RefCell::new(None) };
    static APPLIED_FONT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DARK: Cell<Option<bool>> = const { Cell::new(None) };
}
fn theme_value(theme: Theme) -> i32 {
    match theme {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    }
}
fn selected_theme(choice: &Choice) -> Theme {
    match choice.value() {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => Theme::System,
    }
}
fn apply_theme(theme: Theme) {
    THEME.set(theme);
    let dark = match theme {
        Theme::System => platform::system_dark_mode(),
        Theme::Light => false,
        Theme::Dark => true,
    };
    if DARK.replace(Some(dark)) == Some(dark) {
        return;
    }
    let colors = if dark {
        [0x1d1e22, 0x272727, 0xe9e9e9, 0xa2a9b5, 0x2f3138, 0x2b66d9]
    } else {
        [0xf4f6f8, 0xffffff, 0x202a38, 0x566476, 0xdce2e9, 0x245edb]
    };
    let rgb = |hex| Color::from_hex(hex).to_rgb();
    let (r, g, b) = rgb(colors[0]);
    app::background(r, g, b);
    let (r, g, b) = rgb(colors[1]);
    app::background2(r, g, b);
    let (r, g, b) = rgb(colors[2]);
    app::foreground(r, g, b);
    for (index, hex) in colors.into_iter().enumerate() {
        let (r, g, b) = rgb(hex);
        app::set_color(Color::by_index(16 + index as u8), r, g, b);
    }
    history::colors(dark);
    for (color, hex) in if dark {
        [
            (BORDER, 0x353840),
            (DRAFT, 0xb896e8),
            (FOCUS, 0x6ea6ff),
            (BTN_SURFACE, 0x2c2e34),
        ]
    } else {
        [
            (BORDER, 0xcfd6e0),
            (DRAFT, 0x694497),
            (FOCUS, 0x245edb),
            (BTN_SURFACE, 0xf6f8fa),
        ]
    } {
        let (r, g, b) = rgb(hex);
        app::set_color(color, r, g, b);
    }
    let (r, g, b) = ACCENT.to_rgb();
    app::set_color(Color::Selection, r, g, b);
    if let Some(windows) = app::windows() {
        for w in windows {
            platform::set_window_dark(w.raw_handle() as _, dark);
        }
    }
    app::redraw();
}
fn apply_family(family: Option<String>) {
    FONT_FAMILY.set(family.clone());
    let Some(name) = family.or_else(platform::system_font_family) else {
        return;
    };
    if APPLIED_FONT.with_borrow(|old| old.as_ref() == Some(&name)) {
        return;
    }
    Font::set_font(Font::Helvetica, &format!(" {name}"));
    Font::set_font(Font::HelveticaBold, &format!("B{name}"));
    APPLIED_FONT.set(Some(name));
    app::redraw();
}
fn load_family_choice(choice: &mut Choice, family: &Option<String>, fonts: &[String]) {
    choice.set_value(
        family
            .as_ref()
            .and_then(|name| fonts.iter().position(|f| f == name))
            .map_or(0, |i| i as i32 + 1),
    );
}
fn refresh_system_appearance() {
    if LAST_APPEARANCE_CHECK
        .get()
        .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
    {
        return;
    }
    LAST_APPEARANCE_CHECK.set(Some(Instant::now()));
    if FONT_FAMILY.with_borrow(|name| name.is_none()) {
        apply_family(None);
    }
    if THEME.get() == Theme::System {
        apply_theme(Theme::System);
    }
}
#[derive(Clone, Copy)]
enum Action {
    Edit,
    Numeric(usize),
    HistoryPoints,
    HistoryHeight(i32),
    Node(usize, i32),
    Save,
    SavePresets,
    Load,
    Global,
    Import,
    Presets,
    Takeover,
    Force(bool),
    Auto,
    Font,
    Theme,
    Family,
    Exit,
    Close,
    Retry,
    About,
    Settings,
    Compatibility,
    SaveSettings,
    Select,
}
#[derive(Clone)]
struct Editor {
    draft: ControlConfig,
    selection: [usize; 2],
    temps: [Option<i32>; 2],
    dirty: bool,
    target: Option<String>,
}
impl Editor {
    fn curve(&self, ch: usize) -> &Vec<Point> {
        if ch == 0 {
            &self.draft.cpu_curve
        } else {
            &self.draft.gpu_curve
        }
    }
    fn curve_mut(&mut self, ch: usize) -> &mut Vec<Point> {
        if ch == 0 {
            &mut self.draft.cpu_curve
        } else {
            &mut self.draft.gpu_curve
        }
    }
    fn temperature_bounds(&self, ch: usize) -> (i32, i32) {
        let i = self.selection[ch];
        let points = self.curve(ch);
        let lo = if i == 0 {
            30
        } else {
            points[i - 1].temperature + 1
        };
        let hi = points.get(i + 1).map_or(100, |p| p.temperature - 1);
        (lo, hi)
    }
    fn delete_selected(&mut self, ch: usize) -> bool {
        if self.curve(ch).len() <= 2 {
            return false;
        }
        let i = self.selection[ch];
        self.curve_mut(ch).remove(i);
        self.selection[ch] = i.min(self.curve(ch).len() - 1);
        self.dirty = true;
        true
    }
}
fn label(text: &str) -> Frame {
    let mut f = Frame::default().with_label(text);
    f.set_align(Align::Left | Align::Inside);
    f.set_label_color(INK);
    f
}
fn draw_panel_box(x: i32, y: i32, w: i32, h: i32, fill: Color, border: Color) {
    let radius = 4.min(w.min(h) / 2);
    draw::set_draw_color(fill);
    draw::draw_rounded_rectf(x, y, w, h, radius);
    draw::set_draw_color(border);
    draw::draw_rounded_rect(x, y, w, h, radius);
}
fn control_frame(x: i32, y: i32, w: i32, h: i32, color: Color) {
    draw_panel_box(x, y, w, h, color, BORDER);
}
fn install_control_style() {
    // FLTK uses the input box insets for both text drawing and caret hit testing.
    app::set_frame_type_cb(FrameType::FreeBoxType, draw::draw_rect_fill, 7, 1, 9, 2);
    for frame in [
        FrameType::UpBox,
        FrameType::DownBox,
        FrameType::ThinUpBox,
        FrameType::ThinDownBox,
    ] {
        app::set_frame_type_cb(frame, control_frame, 1, 1, 2, 2);
    }
}
fn estimate_text_width(text: &str, size: i32) -> i32 {
    let wide = size;
    let narrow = (size * 6 + 5) / 10;
    text.chars()
        .map(|ch| if ch.is_ascii() { narrow } else { wide })
        .sum()
}
fn draw_focus_ring(x: i32, y: i32, w: i32, h: i32) {
    draw::set_draw_color(FOCUS);
    draw::draw_rounded_rect(x + 1, y + 1, w - 2, h - 2, 3);
}
fn draw_chevron(x: i32, y: i32, w: i32, h: i32, color: Color) {
    let cx = x + w - 13;
    let cy = y + h / 2;
    draw::set_draw_color(color);
    draw::draw_line(cx - 4, cy - 2, cx, cy + 2);
    draw::draw_line(cx, cy + 2, cx + 4, cy - 2);
}
fn style_button(b: &mut Button, primary: bool) {
    let base = if primary { ACCENT } else { BTN_SURFACE };
    b.set_frame(FrameType::UpBox);
    b.set_color(base);
    b.set_label_color(if primary { Color::White } else { INK });
    b.set_selection_color(base);
    b.handle(move |b, event| {
        match event {
            Event::Enter if b.active_r() => {
                b.set_color(base.lighter());
                b.redraw();
            }
            Event::Leave => {
                b.set_color(base);
                b.redraw();
            }
            _ => {}
        }
        false
    });
}
fn track_hover<W: WidgetBase>(widget: &mut W, redraw_on_click: bool) -> Rc<Cell<bool>> {
    let hovered = Rc::new(Cell::new(false));
    let state = hovered.clone();
    widget.handle(move |w, event| {
        match event {
            Event::Enter | Event::Leave => {
                state.set(event == Event::Enter);
                w.redraw();
            }
            Event::Focus | Event::Unfocus => w.redraw(),
            Event::Push | Event::Released if redraw_on_click => w.redraw(),
            _ => {}
        }
        false
    });
    hovered
}
fn style_force_button(b: &mut Button, active: Rc<Cell<bool>>) {
    let draw_hover = track_hover(b, false);
    b.set_frame(FrameType::FlatBox);
    b.set_label_type(LabelType::None);
    b.draw(move |w| {
        let (x, y, width, height) = (w.x(), w.y(), w.w(), w.h());
        let is_active = active.get();
        let enabled = w.active_r();
        let fill = if is_active {
            Color::color_average(
                history::TEMP,
                PAPER,
                if draw_hover.get() { 0.28 } else { 0.20 },
            )
        } else if enabled && draw_hover.get() {
            BTN_SURFACE.lighter()
        } else {
            BTN_SURFACE
        };
        let border = if is_active {
            history::TEMP
        } else if draw_hover.get() && enabled {
            Color::color_average(history::TEMP, BORDER, 0.5)
        } else {
            BORDER
        };
        draw::push_clip(x, y, width, height);
        draw_panel_box(x, y, width, height, fill, border);
        let dot = 7;
        let dot_x = x + 11;
        let dot_y = y + (height - dot) / 2;
        draw::set_draw_color(if enabled { history::TEMP } else { MUTED });
        draw::draw_pie(dot_x, dot_y, dot, dot, 0., 360.);
        draw::set_font(w.label_font(), w.label_size());
        draw::set_draw_color(if !enabled {
            MUTED
        } else if is_active {
            INK
        } else {
            history::TEMP
        });
        draw::draw_text2(
            &w.label(),
            dot_x + dot + 6,
            y,
            (width - (dot_x - x + dot + 14)).max(1),
            height,
            Align::Center | Align::Inside | Align::Clip,
        );
        if w.has_focus() && enabled {
            draw_focus_ring(x, y, width, height);
        }
        draw::pop_clip();
    });
}
fn section(text: &str) -> Frame {
    let mut f = label(text);
    f.set_label_font(Font::HelveticaBold);
    f.set_label_color(MUTED);
    f
}
fn chart_heading(title: &str, detail: &str) -> Flex {
    let mut row = Flex::default().row();
    let mut title = section(title);
    title.set_label_color(INK);
    let mut detail = label(detail);
    detail.set_align(Align::Right | Align::Inside);
    detail.set_label_color(MUTED);
    row.end();
    row.fixed(&detail, 230);
    row
}
const DEFAULT_HISTORY_HEIGHT: i32 = 162;

fn history_height(requested: i32, available: i32) -> i32 {
    requested.clamp(122, (available - 170).max(122))
}

fn history_splitter(mut handle: Frame, chart: Frame, tx: app::Sender<Action>) {
    handle.set_tooltip("上下拖动调整两侧图表高度，双击恢复默认高度");
    handle.draw(|w| {
        let mid = w.y() + w.h() / 2;
        let center = w.x() + w.w() / 2;
        let active = app::belowmouse::<fltk::widget::Widget>()
            .is_some_and(|v| v.as_widget_ptr() == w.as_widget_ptr());
        draw::set_draw_color(if active { ACCENT } else { BORDER });
        draw::draw_line(w.x(), mid, center - 24, mid);
        draw::draw_line(center + 24, mid, w.x() + w.w() - 1, mid);
        let grip = if active { ACCENT } else { MUTED };
        for dy in [-2, 2] {
            draw::draw_rect_fill(center - 16, mid + dy, 32, 2, grip);
        }
    });
    let mut anchor = None;
    handle.handle(move |w, event| {
        match event {
            Event::Enter | Event::Leave => {
                let cursor = if event == Event::Enter {
                    Cursor::NS
                } else {
                    Cursor::Default
                };
                w.window().unwrap().set_cursor(cursor);
                w.redraw();
            }
            Event::Push if app::event_mouse_button() == app::MouseButton::Left => {
                if app::event_clicks() {
                    tx.send(Action::HistoryHeight(DEFAULT_HISTORY_HEIGHT));
                } else {
                    anchor = Some(app::event_y() + chart.h());
                }
            }
            Event::Drag => {
                if let Some(start) = anchor {
                    tx.send(Action::HistoryHeight(start - app::event_y()));
                }
            }
            Event::Released => anchor = None,
            _ => return false,
        }
        true
    });
}

fn status_tag(text: &str, dot: Option<Rc<Cell<Color>>>, text_color: Color) -> Frame {
    let mut tag = Frame::default().with_label(text);
    tag.set_label_type(LabelType::None);
    tag.set_frame(FrameType::FlatBox);
    tag.set_color(SURFACE);
    tag.draw(move |w| {
        let text = w.label();
        draw::push_clip(w.x(), w.y(), w.w(), w.h());
        draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), SURFACE);
        if text.is_empty() {
            draw::pop_clip();
            return;
        }
        draw::set_font(w.label_font(), w.label_size());
        let (text_width, text_height) = draw::measure(&text, false);
        let dot_extra = if dot.is_some() { 13 } else { 0 };
        let width = (text_width + 16 + dot_extra).min(w.w());
        let height = (text_height + 6).clamp(22, w.h());
        let x = w.x();
        let y = w.y() + (w.h() - height) / 2;
        draw_panel_box(x, y, width, height, PAPER, BORDER);
        let mut text_x = x + 8;
        if let Some(dot_color) = &dot {
            let d = 6;
            draw::set_draw_color(dot_color.get());
            draw::draw_pie(text_x, y + (height - d) / 2, d, d, 0., 360.);
            text_x += d + 6;
        }
        draw::set_draw_color(text_color);
        draw::draw_text2(
            &text,
            text_x,
            y,
            (width - (text_x - x) - 7).max(1),
            height,
            Align::Left | Align::Inside | Align::Clip,
        );
        draw::pop_clip();
    });
    tag
}
fn style_choice(choice: &mut Choice) {
    choice.set_color(PAPER);
    choice.set_text_color(INK);
    let draw_hover = track_hover(choice, false);
    choice.draw(move |w| {
        let (x, y, width, height) = (w.x(), w.y(), w.w(), w.h());
        let active = w.active_r();
        let fill = if active && draw_hover.get() {
            Color::color_average(PAPER, SURFACE, 0.5)
        } else {
            PAPER
        };
        draw::push_clip(x, y, width, height);
        draw_panel_box(x, y, width, height, fill, BORDER);
        draw::set_draw_color(if active { INK } else { MUTED });
        draw::set_font(Font::Helvetica, w.text_size());
        draw::draw_text2(
            w.choice().as_deref().unwrap_or(""),
            x + 8,
            y,
            (width - 28).max(1),
            height,
            Align::Left | Align::Inside | Align::Clip,
        );
        draw_chevron(x, y, width, height, if active { MUTED } else { BORDER });
        if w.has_focus() && active {
            draw_focus_ring(x, y, width, height);
        }
        draw::pop_clip();
    });
}
fn style_menu_button(menu: &mut MenuButton) {
    menu.set_frame(FrameType::FlatBox);
    menu.set_color(BTN_SURFACE);
    menu.set_label_color(INK);
    let draw_hover = track_hover(menu, false);
    menu.draw(move |w| {
        let (x, y, width, height) = (w.x(), w.y(), w.w(), w.h());
        let active = w.active_r();
        let fill = if active && draw_hover.get() {
            BTN_SURFACE.lighter()
        } else {
            BTN_SURFACE
        };
        draw::push_clip(x, y, width, height);
        draw_panel_box(x, y, width, height, fill, BORDER);
        draw::set_draw_color(if active { INK } else { MUTED });
        draw::set_font(w.label_font(), w.label_size());
        draw::draw_text2(
            &w.label(),
            x + 9,
            y,
            (width - 28).max(1),
            height,
            Align::Left | Align::Inside | Align::Clip,
        );
        draw_chevron(x, y, width, height, if active { MUTED } else { BORDER });
        if w.has_focus() && active {
            draw_focus_ring(x, y, width, height);
        }
        draw::pop_clip();
    });
}
fn duty_label(actual: i32, target: Option<i32>) -> String {
    match target {
        Some(target) if actual != target => format!("{actual} -> {target}"),
        _ => actual.to_string(),
    }
}

fn metric(caption: &str, unit: &'static str, color: Color, divider: bool) -> Frame {
    let mut frame = Frame::default().with_label("—");
    // Suppress FLTK's default label pass and draw caption, value, and unit once.
    frame.set_label_type(LabelType::None);
    frame.set_frame(FrameType::FlatBox);
    frame.set_color(PAPER);
    let caption = caption.to_owned();
    frame.draw(move |w| {
        draw::push_clip(w.x(), w.y(), w.w(), w.h());
        draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), PAPER);
        if divider {
            draw::set_draw_color(BORDER);
            draw::draw_line(w.x(), w.y() + 10, w.x(), w.y() + w.h() - 10);
        }
        let size = UI_TEXT_SIZE.get().clamp(11, 16);
        let cap_size = size - 1;
        draw::set_font(Font::Helvetica, cap_size);
        let unit_width = draw::measure(unit, false).0;
        draw::set_draw_color(MUTED);
        draw::draw_text2(
            &caption,
            w.x(),
            w.y() + 8,
            w.w(),
            cap_size + 4,
            Align::Center | Align::Inside | Align::Clip,
        );
        let value = w.label();
        let val_y = w.y() + 12 + cap_size;
        draw::set_font(Font::HelveticaBold, size + 7);
        let value_width = draw::measure(&value, false).0;
        let value_x = w.x() + (w.w() - value_width - 4 - unit_width) / 2;
        draw::set_draw_color(color);
        draw::draw_text2(
            &value,
            value_x,
            val_y,
            value_width,
            size + 12,
            Align::Left | Align::Inside,
        );
        draw::set_font(Font::Helvetica, cap_size);
        draw::set_draw_color(MUTED);
        draw::draw_text2(
            unit,
            value_x + value_width + 4,
            val_y + 4,
            unit_width,
            size + 10,
            Align::Left | Align::Inside,
        );
        draw::pop_clip();
    });
    frame
}
fn button(text: &str, action: Action, tx: app::Sender<Action>) -> Button {
    let mut b = Button::default().with_label(text);
    style_button(&mut b, false);
    b.set_callback(move |_| tx.send(action));
    b
}
fn style_spinner(s: &mut Spinner) {
    s.set_frame(FrameType::NoBox);
    s.set_color(PAPER);
    s.set_text_color(INK);
    s.set_selection_color(ACCENT);
    s.set_label_color(MUTED);
    if let Some(group) = s.as_group() {
        for i in 0..group.children() {
            if let Some(mut widget) = group.child(i) {
                widget.set_frame(if i == 0 {
                    FrameType::FreeBoxType
                } else {
                    FrameType::FlatBox
                });
                widget.set_color(if i == 0 { PAPER } else { BTN_SURFACE });
            }
        }
    }
    s.handle(|w, event| {
        if matches!(
            event,
            Event::Enter | Event::Move | Event::Leave | Event::Focus | Event::Unfocus
        ) && let Some(group) = w.as_group()
        {
            let (mx, my) = (app::event_x(), app::event_y());
            let inside_screen = matches!(event, Event::Enter | Event::Move);
            for i in 1..=2 {
                if let Some(mut btn) = group.child(i) {
                    let over = inside_screen
                        && w.active_r()
                        && mx >= btn.x()
                        && mx < btn.x() + btn.w()
                        && my >= btn.y()
                        && my < btn.y() + btn.h();
                    let desired = if over {
                        BTN_SURFACE.lighter()
                    } else {
                        BTN_SURFACE
                    };
                    if btn.color() != desired {
                        btn.set_color(desired);
                        btn.redraw();
                    }
                }
            }
            if matches!(event, Event::Focus | Event::Unfocus) {
                w.redraw();
            }
        }
        false
    });
    s.draw(|w| {
        let (x, y, width, height) = (w.x(), w.y(), w.w(), w.h());
        let focused = w.has_focus()
            || w.as_group()
                .and_then(|g| g.child(0))
                .is_some_and(|c| c.has_focus());
        if let Some(btn) = w.as_group().and_then(|g| g.child(1)) {
            draw::set_draw_color(BORDER);
            draw::draw_line(btn.x(), y + 1, btn.x(), y + height - 2);
            draw::draw_line(btn.x(), y + height / 2, x + width - 2, y + height / 2);
        }
        draw::set_draw_color(if focused && w.active_r() {
            FOCUS
        } else {
            BORDER
        });
        draw::draw_rounded_rect(x, y, width, height, 4);
    });
}
fn spin(min: f64, max: f64, val: f64, action: Action, tx: app::Sender<Action>) -> Spinner {
    let mut s = Spinner::default();
    s.set_range(min, max);
    s.set_step(1.);
    s.set_value(val);
    style_spinner(&mut s);
    s.set_callback(move |_| tx.send(action));
    s
}
fn style_checkbox(b: &mut CheckButton, bg: Color) {
    b.set_label_type(LabelType::None);
    b.set_frame(FrameType::NoBox);
    b.set_down_frame(FrameType::NoBox);
    b.set_color(bg);
    b.set_selection_color(ACCENT);
    let draw_hover = track_hover(b, true);
    b.draw(move |w| {
        let (x, y, width, height) = (w.x(), w.y(), w.w(), w.h());
        let active = w.active_r();
        let checked = w.value();
        let size = w.label_size().clamp(11, 18);
        let box_sz = (size + 2).clamp(13, 18);
        let bx = x + 2;
        let by = y + (height - box_sz) / 2;
        draw::push_clip(x, y, width, height);
        draw::draw_rect_fill(x, y, width, height, bg);
        if checked {
            let fill = if active { ACCENT } else { MUTED };
            draw_panel_box(bx, by, box_sz, box_sz, fill, fill);
            draw::set_draw_color(Color::White);
            draw::set_line_style(draw::LineStyle::Solid, 2);
            let x1 = bx + box_sz * 22 / 100;
            let y1 = by + box_sz * 52 / 100;
            let x2 = bx + box_sz * 44 / 100;
            let y2 = by + box_sz * 74 / 100;
            let x3 = bx + box_sz * 78 / 100;
            let y3 = by + box_sz * 28 / 100;
            draw::draw_line(x1, y1, x2, y2);
            draw::draw_line(x2, y2, x3, y3);
            draw::set_line_style(draw::LineStyle::Solid, 0);
        } else {
            let border = if active && draw_hover.get() {
                MUTED
            } else {
                BORDER
            };
            draw_panel_box(bx, by, box_sz, box_sz, PAPER, border);
        }
        if w.has_focus() && active {
            draw::set_draw_color(FOCUS);
            draw::draw_rounded_rect(bx - 2, by - 2, box_sz + 4, box_sz + 4, 4);
        }
        draw::set_font(w.label_font(), w.label_size());
        draw::set_draw_color(if active { INK } else { MUTED });
        draw::draw_text2(
            &w.label(),
            bx + box_sz + 7,
            y,
            (width - (bx - x + box_sz + 9)).max(1),
            height,
            Align::Left | Align::Inside | Align::Clip,
        );
        draw::pop_clip();
    });
}
fn checkbox(text: &str, val: bool, bg: Color) -> CheckButton {
    let mut b = CheckButton::default().with_label(text);
    b.set_value(val);
    style_checkbox(&mut b, bg);
    b
}
fn check(text: &str, val: bool, bg: Color, action: Action, tx: app::Sender<Action>) -> CheckButton {
    let mut b = checkbox(text, val, bg);
    b.set_callback(move |_| tx.send(action));
    b
}
fn apply_font(group: &mut Group, size: i32) {
    for i in 0..group.children() {
        if let Some(mut w) = group.child(i) {
            w.set_label_size(size);
            if let Some(mut g) = w.as_group() {
                apply_font(&mut g, size);
            }
        }
    }
}
fn hover_position(w: &Frame, x: i32, y: i32, width: i32, height: i32) -> (i32, i32) {
    let x = if x + 14 + width <= w.x() + w.w() {
        x + 14
    } else {
        x - width - 14
    }
    .max(w.x() + 2);
    let y = (y - height - 10).clamp(w.y() + 2, (w.y() + w.h() - height - 2).max(w.y() + 2));
    (x, y)
}
fn hover_box(w: &Frame, x: i32, y: i32, text: &str) {
    draw::set_font(Font::Helvetica, UI_TEXT_SIZE.get().clamp(11, 16));
    let (tw, th) = draw::measure(text, false);
    let width = tw + 18;
    let height = th + 12;
    let (x, y) = hover_position(w, x, y, width, height);
    draw::push_clip(w.x(), w.y(), w.w(), w.h());
    control_frame(x, y, width, height, SURFACE);
    draw::set_draw_color(INK);
    draw::draw_text2(text, x + 9, y + 6, tw, th, Align::Left | Align::Inside);
    draw::pop_clip();
}
struct CurvePlot {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}
impl CurvePlot {
    fn new(w: &Frame) -> Self {
        Self {
            left: w.x() + 44,
            top: w.y() + 24,
            width: w.w() - 62,
            height: w.h() - 56,
        }
    }
    fn x(&self, temp: i32) -> i32 {
        self.left + (f64::from(temp - 30) * f64::from(self.width) / 70.0).round() as i32
    }
    fn y(&self, duty: i32) -> i32 {
        self.top + (f64::from(100 - duty) * f64::from(self.height) / 100.0).round() as i32
    }
    fn point(&self, x: i32, y: i32) -> (i32, i32) {
        let temp = 30.0 + f64::from(x - self.left) * 70.0 / f64::from(self.width.max(1));
        let duty = 100.0 - f64::from(y - self.top) * 100.0 / f64::from(self.height.max(1));
        (
            (temp.round() as i32).clamp(30, 100),
            (duty.round() as i32).clamp(0, 100),
        )
    }
    fn node_at(&self, points: &[Point], x: i32, y: i32) -> Option<usize> {
        points
            .iter()
            .enumerate()
            .filter_map(|(index, p)| {
                let dx = self.x(p.temperature) - x;
                let dy = self.y(p.duty) - y;
                (dx.abs() < 12 && dy.abs() < 12).then_some((dx * dx + dy * dy, index))
            })
            .min()
            .map(|(_, index)| index)
    }
}
fn draw_area_segment(x0: i32, y0: i32, x1: i32, y1: i32, bottom: i32) {
    if x1 <= x0 {
        return;
    }
    draw::begin_polygon();
    draw::vertex(f64::from(x0), f64::from(y0));
    draw::vertex(f64::from(x1), f64::from(y1));
    draw::vertex(f64::from(x1), f64::from(bottom));
    draw::vertex(f64::from(x0), f64::from(bottom));
    draw::end_polygon();
}
fn canvas(ch: usize, editor: Rc<RefCell<Editor>>) -> Frame {
    let mut f = Frame::default();
    f.set_frame(FrameType::FlatBox);
    f.set_color(SURFACE);
    let hover = Rc::new(Cell::new(None::<(i32, i32)>));
    let draw_hover = hover.clone();
    let e = editor.clone();
    f.draw(move |w| {
        draw::push_clip(w.x(), w.y(), w.w(), w.h());
        control_frame(w.x(), w.y(), w.w(), w.h(), PAPER);
        let plot = CurvePlot::new(w);
        let CurvePlot {
            left: l,
            top: t,
            width,
            height,
        } = plot;
        if width <= 0 || height <= 0 {
            draw::pop_clip();
            return;
        }
        let px = |v| plot.x(v);
        let py = |v| plot.y(v);
        let e = e.borrow();
        let points = e.curve(ch);
        let bottom = t + height;
        let area_fill = Color::color_average(DRAFT, PAPER, 0.10);
        draw::push_clip(l, t, width + 1, height + 1);
        draw::set_draw_color(area_fill);
        draw_area_segment(
            px(30),
            py(points[0].duty),
            px(points[0].temperature),
            py(points[0].duty),
            bottom,
        );
        let segment_end_y = |p: &[Point]| py(if e.draft.linear { p[1].duty } else { p[0].duty });
        for p in points.windows(2) {
            draw_area_segment(
                px(p[0].temperature),
                py(p[0].duty),
                px(p[1].temperature),
                segment_end_y(p),
                bottom,
            );
        }
        let last = points.last().unwrap();
        draw_area_segment(
            px(last.temperature),
            py(last.duty),
            px(100),
            py(last.duty),
            bottom,
        );
        draw::pop_clip();
        let text_size = UI_TEXT_SIZE.get().clamp(11, 16);
        draw::set_font(Font::Helvetica, (text_size - 1).max(11));
        let subtle_grid = Color::color_average(GRID, PAPER, 0.72);
        for temp in (30..=100).step_by(10) {
            draw::set_draw_color(subtle_grid);
            draw::draw_line(px(temp), t, px(temp), bottom);
            draw::set_draw_color(MUTED);
            draw::draw_text2(
                &temp.to_string(),
                px(temp) - 16,
                bottom + 6,
                32,
                20,
                Align::Center | Align::Inside,
            );
        }
        for duty in (0..=100).step_by(25) {
            draw::set_draw_color(subtle_grid);
            draw::draw_line(l, py(duty), l + width, py(duty));
            draw::set_draw_color(MUTED);
            draw::draw_text2(
                &duty.to_string(),
                w.x() + 4,
                py(duty) - 10,
                34,
                20,
                Align::Right | Align::Inside,
            );
        }
        if let Some(temp) = e.temps[ch] {
            let x = px(temp.clamp(30, 100));
            draw::set_draw_color(history::TEMP);
            draw::set_line_style(draw::LineStyle::Dash, 1);
            draw::draw_line(x, t, x, bottom);
            draw::set_line_style(draw::LineStyle::Solid, 0);
            let caption = format!("{temp} °C");
            let pill_w = (draw::measure(&caption, false).0 + 12).min(width);
            let pill_x = (x - pill_w / 2).clamp(l, l + width - pill_w);
            draw_panel_box(
                pill_x,
                w.y() + 4,
                pill_w,
                17,
                Color::color_average(history::TEMP, PAPER, 0.16),
                history::TEMP,
            );
            draw::set_draw_color(history::TEMP);
            draw::draw_text2(
                &caption,
                pill_x,
                w.y() + 4,
                pill_w,
                17,
                Align::Center | Align::Inside,
            );
        }
        draw::set_draw_color(DRAFT);
        draw::set_line_style(draw::LineStyle::Solid, 2);
        draw::draw_line(
            px(30),
            py(points[0].duty),
            px(points[0].temperature),
            py(points[0].duty),
        );
        for p in points.windows(2) {
            draw::draw_line(
                px(p[0].temperature),
                py(p[0].duty),
                px(p[1].temperature),
                segment_end_y(p),
            );
            if !e.draft.linear {
                draw::draw_line(
                    px(p[1].temperature),
                    py(p[0].duty),
                    px(p[1].temperature),
                    py(p[1].duty),
                );
            }
        }
        draw::draw_line(px(last.temperature), py(last.duty), px(100), py(last.duty));
        draw::set_line_style(draw::LineStyle::Solid, 0);
        let hovered_node = draw_hover
            .get()
            .and_then(|(mx, my)| plot.node_at(points, w.x() + mx, w.y() + my));
        for (i, p) in points.iter().enumerate() {
            let (x, y) = (px(p.temperature), py(p.duty));
            let selected = e.selection[ch] == i;
            if hovered_node == Some(i) && !selected {
                draw::set_draw_color(Color::color_average(DRAFT, PAPER, 0.45));
                draw::draw_pie(x - 6, y - 6, 12, 12, 0., 360.);
            }
            let r = if selected { 6 } else { 4 };
            draw::set_draw_color(DRAFT);
            draw::draw_pie(x - r, y - r, 2 * r, 2 * r, 0., 360.);
            if selected {
                draw::set_draw_color(PAPER);
                draw::draw_pie(x - 3, y - 3, 6, 6, 0., 360.);
            }
        }
        if w.has_focus() {
            draw_focus_ring(w.x(), w.y(), w.w(), w.h());
        }
        if let Some((mx, my)) = draw_hover.get()
            && let Some(i) = hovered_node
        {
            let p = &points[i];
            hover_box(
                w,
                w.x() + mx,
                w.y() + my,
                &format!("节点 {} · {} °C → {} %", i + 1, p.temperature, p.duty),
            );
        }
        draw::pop_clip();
    });
    let mut dragging = false;
    f.handle(move |w, event| {
        match event {
            Event::Enter | Event::Move | Event::Drag | Event::Push | Event::Released => {
                hover.set(Some((app::event_x() - w.x(), app::event_y() - w.y())));
                w.redraw();
            }
            Event::Leave | Event::Hide => {
                hover.set(None);
                w.redraw();
            }
            _ => {}
        }
        if event == Event::Push {
            let _ = w.take_focus();
        }
        let mut e = editor.borrow_mut();
        let plot = CurvePlot::new(w);
        let (x, y) = (app::event_x(), app::event_y());
        let (temp, duty) = plot.point(x, y);
        match event {
            Event::Enter | Event::Move | Event::Leave => true,
            Event::Push => {
                let index = plot.node_at(e.curve(ch), x, y);
                if let Some(i) = index {
                    e.selection[ch] = i;
                    dragging = true;
                } else if app::event_clicks()
                    && e.curve(ch).len() < 16
                    && !e.curve(ch).iter().any(|p| p.temperature == temp)
                {
                    let i = e.curve(ch).partition_point(|p| p.temperature < temp);
                    e.curve_mut(ch).insert(
                        i,
                        Point {
                            temperature: temp,
                            duty,
                        },
                    );
                    e.selection[ch] = i;
                    e.dirty = true;
                }
                true
            }
            Event::Drag if dragging => {
                let i = e.selection[ch];
                let (lo, hi) = e.temperature_bounds(ch);
                e.curve_mut(ch)[i] = Point {
                    temperature: temp.clamp(lo, hi),
                    duty,
                };
                e.dirty = true;
                true
            }
            Event::Released => {
                dragging = false;
                true
            }
            Event::Unfocus => {
                dragging = false;
                w.redraw();
                true
            }
            Event::Focus => {
                w.redraw();
                true
            }
            Event::KeyDown => {
                let i = e.selection[ch];
                let key = app::event_key();
                let n = if app::event_state().contains(Shortcut::Shift) {
                    5
                } else {
                    1
                };
                if key == Key::Delete {
                    if !e.delete_selected(ch) {
                        return false;
                    }
                } else if [Key::Left, Key::Right, Key::Up, Key::Down].contains(&key) {
                    let (lo, hi) = e.temperature_bounds(ch);
                    let p = &mut e.curve_mut(ch)[i];
                    if key == Key::Left {
                        p.temperature = (p.temperature - n).max(lo)
                    }
                    if key == Key::Right {
                        p.temperature = (p.temperature + n).min(hi)
                    }
                    if key == Key::Up {
                        p.duty = (p.duty + n).min(100)
                    }
                    if key == Key::Down {
                        p.duty = (p.duty - n).max(0)
                    }
                    e.dirty = true;
                } else {
                    return false;
                }
                w.redraw();
                true
            }
            _ => false,
        }
    });
    f
}
struct Fields {
    interval: Spinner,
    history_points: Spinner,
    transition: Spinner,
    threshold: Spinner,
    linear: CheckButton,
    soft: CheckButton,
    take: CheckButton,
    auto: CheckButton,
    autorun: CheckButton,
    close: CheckButton,
    start_to_tray: CheckButton,
    font: Spinner,
    theme: Choice,
    family: Choice,
    installed_fonts: Vec<String>,
}
impl Fields {
    fn selected_family(&self) -> Option<String> {
        self.family
            .value()
            .checked_sub(1)
            .and_then(|i| self.installed_fonts.get(i as usize))
            .cloned()
    }
    fn appearance_dirty(&self, s: &Settings) -> bool {
        self.font.value() as i32 != s.font_size
            || self.history_points.value() as usize != s.history_points
            || selected_theme(&self.theme) != s.theme
            || self.selected_family() != s.font_family
            || self.autorun.value() != s.auto_run
            || self.close.value() != s.close_to_tray
            || self.start_to_tray.value() != s.start_to_tray
    }
    fn text_size(&mut self, size: i32) {
        UI_TEXT_SIZE.set(size);
        self.theme.set_text_size(size);
        self.family.set_text_size(size);
        for s in [
            &mut self.interval,
            &mut self.history_points,
            &mut self.transition,
            &mut self.threshold,
            &mut self.font,
        ] {
            s.set_text_size(size);
        }
    }
    fn load(&mut self, c: &ControlConfig) {
        self.interval.set_value(c.update_interval * 1000.0);
        self.transition.set_value(c.transition_temp as f64);
        self.threshold.set_value(c.force_temp as f64);
        self.linear.set_value(c.linear);
        self.soft.set_value(c.soft_control);
        self.take.set_value(c.take_over);
    }
    fn read(&self, e: &mut Editor) {
        e.draft.update_interval = self.interval.value() / 1000.0;
        e.draft.transition_temp = self.transition.value() as i32;
        e.draft.force_temp = self.threshold.value() as i32;
        e.draft.linear = self.linear.value();
        e.draft.soft_control = self.soft.value();
    }
}
fn sampling_summary(points: usize, interval_ms: i32) -> String {
    let seconds = (points - 1) as f64 * interval_ms as f64 / 1000.0;
    format!("预计跨度 {seconds:.1} 秒  ·  采样间隔随预设保存，历史点数全局共用")
}

fn channel_summary(s: &Snapshot, ch: usize) -> String {
    let name = if ch == 0 { "CPU" } else { "GPU" };
    if let Some(c) = s.sample.as_ref().and_then(|x| x.channels.get(ch)) {
        format!(
            "{name}  {}°C   实际 {}%   {} RPM 目标 {}% · 节点 {}",
            c.temperature,
            c.duty,
            c.rpm.map_or("--".into(), |r| r.to_string()),
            s.targets.get(ch).map_or("--".into(), ToString::to_string),
            s.levels.get(ch).map_or("--".into(), ToString::to_string)
        )
    } else {
        format!("{name}   -- °C    -- %    -- RPM")
    }
}

fn about_details(
    snapshot: Option<&Snapshot>,
    settings: &Settings,
    path: &std::path::Path,
) -> String {
    let mut text = String::new();
    if let Some(s) = snapshot {
        let profile = s.active.as_deref().unwrap_or("Global");
        let control = match &s.active {
            Some(name) => settings
                .presets
                .iter()
                .find(|p| p.name == *name)
                .map(|p| &p.control),
            None => Some(&settings.global),
        };
        text.push_str(&format!("运行配置    {profile}    ·    {}\n", s.mode));
        if let Some(c) = control {
            text.push_str(&format!(
                "采样间隔    {:.0} ms    ·    历史容量 {} 点    ·    预设 {} 个\n",
                c.update_interval * 1000.,
                settings.history_points,
                settings.presets.len()
            ));
        }
        text.push_str(&format!(
            "\n风扇快照\n{}\n{}\n",
            channel_summary(s, 0),
            channel_summary(s, 1)
        ));
        if let Some(error) = &s.error {
            text.push_str(&format!("当前异常    {error}\n"));
        }
    }
    let hardware = snapshot
        .map(|s| s.description.as_str())
        .unwrap_or("尚未收到硬件状态");
    text.push_str(&format!(
        "\n硬件连接\n{hardware}\n\n配置文件\n{}",
        path.display()
    ));
    text
}

fn capture(window: &mut Window, filename: &str) {
    if let Ok(image) = draw::capture_window(window) {
        let mut bytes = format!("P6\n{} {}\n255\n", image.data_w(), image.data_h()).into_bytes();
        bytes.extend_from_slice(&image.to_rgb_data());
        let _ = std::fs::write(std::env::temp_dir().join(filename), bytes);
    }
}
pub fn startup_error(message: &str) {
    let _app = app::App::default().with_scheme(app::Scheme::Base);
    install_control_style();
    apply_family(None);
    apply_theme(Theme::System);
    let (_native_tx, native_rx) = mpsc::channel();
    let (tx, _) = app::channel::<Action>();
    dialogs::alert(&native_rx, tx, message);
}
pub fn run(
    mut settings: Settings,
    path: PathBuf,
    mut worker: Worker,
    load_error: Option<String>,
    demo: bool,
    smoke: bool,
) {
    let _application = app::App::default().with_scheme(app::Scheme::Base);
    install_control_style();
    UI_TEXT_SIZE.set(settings.font_size * 4 / 3);
    let mut installed_fonts: Vec<String> = app::get_font_names()
        .into_iter()
        .filter_map(|name| name.strip_prefix(' ').map(str::to_owned))
        .filter(|name| !name.starts_with('@'))
        .collect();
    installed_fonts.sort();
    installed_fonts.dedup();
    // Preserve a saved choice if a font was removed, allowing Windows font substitution.
    if let Some(name) = &settings.font_family
        && !installed_fonts.contains(name)
    {
        installed_fonts.push(name.clone());
    }
    apply_family(settings.font_family.clone());
    apply_theme(settings.theme);
    app::set_visible_focus(true);
    let (tx, rx) = app::channel::<Action>();
    let editor = Rc::new(RefCell::new(Editor {
        draft: settings.global.clone(),
        selection: [0, 0],
        temps: [None, None],
        dirty: false,
        target: None,
    }));
    let placement_path = path.with_file_name(placement::FILE_NAME);
    let mut saved_placement = (!smoke)
        .then(|| placement::Placement::load(&placement_path))
        .flatten();
    let mut window_placement =
        placement::Placement::for_startup(saved_placement, settings.font_size);
    let mut placement_changed_at = None;
    let mut win = Window::default()
        .with_size(window_placement.width, window_placement.height)
        .with_pos(window_placement.x, window_placement.y)
        .with_label("ClevoFanControl · x64");
    if let Ok(icon) = fltk::image::PngImage::from_data(include_bytes!("../assets/Fan.png")) {
        win.set_icon(Some(icon));
    }
    win.set_color(PAPER);
    let mut root = Flex::default_fill().column();
    root.set_pad(0);

    let mut header = Flex::default().row();
    header.set_margin(9);
    header.set_pad(8);
    header.set_color(SURFACE);
    header.set_frame(FrameType::FlatBox);
    let init_size = (settings.font_size * 4 / 3).min(16);
    let tag_width =
        |text: &str, extra: i32, size: i32| (estimate_text_width(text, size) + extra).min(174);
    let mut running = status_tag("运行：—", None, INK);
    header.fixed(&running, tag_width("运行：—", 22, init_size));
    let mode_dot = Rc::new(Cell::new(MUTED));
    let init_mode = if demo {
        "模拟 · 正在启动…"
    } else {
        "正在连接硬件…"
    };
    let mut mode = status_tag(init_mode, Some(mode_dot.clone()), INK);
    header.fixed(&mode, tag_width(init_mode, 34, init_size));
    let edit_caption = section("编辑：");
    header.fixed(&edit_caption, estimate_text_width("编辑：", init_size) + 6);
    let mut choice = Choice::default();
    style_choice(&mut choice);
    let manager = button("管理预设", Action::Presets, tx);
    header.fixed(&manager, tag_width("管理预设", 28, init_size));
    let auto = check(
        "自动匹配预设",
        settings.auto_switch,
        SURFACE,
        Action::Auto,
        tx,
    );
    header.fixed(&auto, tag_width("自动匹配预设", 34, init_size));
    let settings_button = button("设置", Action::Settings, tx);
    header.fixed(
        &settings_button,
        (estimate_text_width("设置", init_size) + 34).max(60),
    );
    let about = button("关于", Action::About, tx);
    header.fixed(
        &about,
        (estimate_text_width("关于", init_size) + 34).max(60),
    );
    header.end();
    root.fixed(&header, 46);

    let mut header_divider = Frame::default();
    header_divider.set_frame(FrameType::FlatBox);
    header_divider.set_color(BORDER);
    root.fixed(&header_divider, 1);

    let mut scroll = Scroll::default();
    scroll.set_type(ScrollType::Vertical);
    let mut workspace = Flex::default().with_size(win.w(), win.h() - 190).row();
    workspace.set_margin(12);
    workspace.set_pad(10);
    let history = Rc::new(RefCell::new(history::History::new(settings.history_points)));
    let mut history_canvases = vec![];
    let mut channels = vec![];
    let mut requested_history_height = DEFAULT_HISTORY_HEIGHT;
    let mut canvases = vec![];
    let mut readings = vec![];
    let mut numbers = vec![];
    let mut curve_details = vec![];

    for (ch, name) in ["CPU", "GPU"].into_iter().enumerate() {
        let mut channel = Flex::default().column();
        channel.set_frame(FrameType::ThinUpBox);
        channel.set_color(SURFACE);
        channel.set_margin(10);
        channel.set_pad(7);
        let heading = chart_heading(name, "实时监控与调速策略");
        channel.fixed(&heading, 22);

        let mut telemetry = Flex::default().row();
        telemetry.set_frame(FrameType::ThinUpBox);
        telemetry.set_color(PAPER);
        telemetry.set_margin(1);
        telemetry.set_pad(0);
        let mut metrics = [
            metric("温度", "°C", history::TEMP, false),
            metric("实际/目标占空比", "%", history::DUTY, true),
            metric("实际转速", "RPM", history::RPM, true),
        ];
        metrics[1].set_tooltip("目标占空比由当前运行配置计算（曲线编辑区显示草稿）");
        readings.push(metrics);
        telemetry.end();
        channel.fixed(&telemetry, 60);

        let heading = chart_heading("曲线编辑", "温度 °C → 占空比 %");
        if let Some(detail) = heading.child(1) {
            curve_details.push(detail);
        }
        channel.fixed(&heading, 22);
        canvases.push(canvas(ch, editor.clone()));
        let mut node_bar = Flex::default().row();
        node_bar.set_pad(4);
        let mut node_lbl = label("节点");
        node_lbl.set_label_color(MUTED);
        node_bar.fixed(&node_lbl, 34);
        let mut node = spin(1., 16., 1., Action::Numeric(ch), tx);
        node.set_tooltip("选中节点编号");
        node_bar.fixed(&node, 48);
        let mut temp = spin(30., 100., 45., Action::Numeric(ch), tx);
        temp.set_tooltip("节点温度（°C）");
        node_bar.fixed(&temp, 56);
        let mut temp_unit = label("°C");
        temp_unit.set_label_color(MUTED);
        node_bar.fixed(&temp_unit, 19);
        let mut duty = spin(0., 100., 40., Action::Numeric(ch), tx);
        duty.set_tooltip("节点占空比（%）");
        node_bar.fixed(&duty, 56);
        let mut duty_unit = label("%");
        duty_unit.set_label_color(MUTED);
        node_bar.fixed(&duty_unit, 15);
        Frame::default();
        let add = button("添加", Action::Node(ch, 1), tx);
        node_bar.fixed(&add, 48);
        let delete = button("删除", Action::Node(ch, -1), tx);
        node_bar.fixed(&delete, 48);
        let reset = button("重置曲线", Action::Node(ch, 0), tx);
        node_bar.fixed(&reset, 78);
        node_bar.end();
        channel.fixed(&node_bar, 30);
        numbers.push((node, temp, duty));

        let mut heading = Flex::default().row();
        heading.set_pad(12);
        let mut title = section("采样历史");
        title.set_label_color(INK);
        heading.fixed(&title, 86);
        let handle = Frame::default();
        let mut detail = label("只读");
        detail.set_label_color(MUTED);
        detail.set_align(Align::Right | Align::Inside);
        heading.fixed(&detail, 86);
        heading.end();
        channel.fixed(&heading, 24);
        let chart = history::chart(ch, history.clone());
        history_splitter(handle, chart.clone(), tx);
        channel.fixed(&chart, DEFAULT_HISTORY_HEIGHT);
        history_canvases.push(chart);
        channel.end();
        channels.push(channel);
    }
    workspace.end();
    scroll.end();

    let mut dock_divider = Frame::default();
    dock_divider.set_frame(FrameType::FlatBox);
    dock_divider.set_color(BORDER);
    root.fixed(&dock_divider, 1);

    let mut dock = Flex::default().column();
    dock.set_frame(FrameType::FlatBox);
    dock.set_color(SURFACE);
    dock.set_margin(10);
    dock.set_pad(8);
    let mut controls = Flex::default().row();
    controls.set_pad(8);
    let heading = section("控制设置");
    controls.fixed(&heading, 76);
    let caption = label("温度滞回");
    controls.fixed(&caption, 68);
    let transition = spin(
        0.,
        10.,
        settings.global.transition_temp as f64,
        Action::Edit,
        tx,
    );
    controls.fixed(&transition, 60);
    let unit = label("°C");
    controls.fixed(&unit, 20);
    let caption = label("冷却至低于");
    controls.fixed(&caption, 84);
    let threshold = spin(
        0.,
        100.,
        settings.global.force_temp as f64,
        Action::Edit,
        tx,
    );
    controls.fixed(&threshold, 62);
    let unit = label("°C");
    controls.fixed(&unit, 20);
    let lin = check(
        "线性插值",
        settings.global.linear,
        SURFACE,
        Action::Edit,
        tx,
    );
    controls.fixed(&lin, 96);
    let soft = check(
        "平滑调速",
        settings.global.soft_control,
        SURFACE,
        Action::Edit,
        tx,
    );
    controls.fixed(&soft, 96);
    let take = check(
        "软件接管",
        settings.global.take_over,
        SURFACE,
        Action::Takeover,
        tx,
    );
    controls.fixed(&take, 96);
    let mut draft_status = status_tag("", None, DRAFT);
    controls.end();
    dock.fixed(&controls, 32);

    let mut actions = Flex::default().row();
    actions.set_pad(8);
    let force_active = Rc::new(Cell::new(false));
    let mut force = Button::default().with_label("强制冷却 95%");
    style_force_button(&mut force, force_active.clone());
    force.set_tooltip("一次性冷却，达到阈值后返回原运行策略");
    let requested = force_active.clone();
    force.set_callback(move |b| {
        let enabled = !requested.get();
        requested.set(enabled);
        b.redraw();
        tx.send(Action::Force(enabled));
    });
    actions.fixed(&force, 148);
    let mut notice = label(
        load_error
            .as_deref()
            .unwrap_or("拖动节点 · 双击插入 · 方向键微调 · Shift ×5 · Delete 删除"),
    );
    notice.set_label_color(MUTED);
    notice.set_align(Align::Left | Align::Inside | Align::Wrap | Align::Clip);
    let mut more = MenuButton::default().with_label("更多");
    style_menu_button(&mut more);
    for (text, action) in [
        ("重新加载", Action::Load),
        ("恢复全局", Action::Global),
        ("导入旧配置", Action::Import),
        ("重试连接", Action::Retry),
        ("退出", Action::Exit),
    ] {
        more.add(text, Shortcut::None, MenuFlag::Normal, move |_| {
            tx.send(action)
        });
    }
    actions.fixed(&more, 82);
    let mut save = button("保存并应用", Action::Save, tx);
    style_button(&mut save, true);
    actions.fixed(&save, 134);
    actions.end();
    dock.fixed(&actions, 36);
    dock.end();
    root.fixed(&dock, 96);
    root.end();
    win.end();
    win.resizable(&root);
    scroll.resize_callback(move |s, x, y, w, h| {
        let minimum = 590;
        let width = if h < minimum {
            w - app::scrollbar_size()
        } else {
            w
        };
        workspace.resize(x, y - s.yposition(), width, h.max(minimum));
    });
    win.size_range(placement::MIN_WIDTH, placement::MIN_HEIGHT, 0, 0);
    win.set_callback(move |_| tx.send(Action::Close));
    let mut settings_window = Window::default()
        .with_size(760, 612)
        .with_label("设置")
        .center_screen();
    settings_window.set_color(PAPER);
    let mut settings_root = Flex::default_fill().column();
    settings_root.set_margin(20);
    settings_root.set_pad(10);
    let mut summary = Flex::default().row();
    summary.set_color(SURFACE);
    summary.set_frame(FrameType::FlatBox);
    summary.set_margin(10);
    summary.set_pad(12);
    let mut active_profile = label("");
    let mut edited_profile = label("");
    for item in [&mut active_profile, &mut edited_profile] {
        item.set_align(Align::Left | Align::Inside | Align::Clip);
    }
    summary.end();
    settings_root.fixed(&summary, 50);
    let heading = section("采样与历史");
    settings_root.fixed(&heading, 28);
    let mut row = Flex::default().row();
    row.set_pad(16);
    label("历史点数");
    let history_points = spin(
        10.,
        300.,
        settings.history_points as f64,
        Action::HistoryPoints,
        tx,
    );
    row.fixed(&history_points, 132);
    label("采样间隔（ms）");
    let mut interval = spin(
        200.,
        10000.,
        settings.global.update_interval * 1000.0,
        Action::Edit,
        tx,
    );
    interval.set_tooltip("200–10000 ms/次，保存并应用后生效");
    row.fixed(&interval, 132);
    row.end();
    settings_root.fixed(&row, 38);
    let mut sampling_note = label("");
    sampling_note.set_label_color(MUTED);
    settings_root.fixed(&sampling_note, 28);
    let heading = section("窗口与外观");
    settings_root.fixed(&heading, 28);
    let mut row = Flex::default().row();
    row.set_pad(12);
    let autorun = check("登录时启动", settings.auto_run, PAPER, Action::Edit, tx);
    let close = check(
        "关闭时隐藏到托盘",
        settings.close_to_tray,
        PAPER,
        Action::Edit,
        tx,
    );
    let start_to_tray = check(
        "启动后进入托盘",
        settings.start_to_tray,
        PAPER,
        Action::Edit,
        tx,
    );
    row.end();
    settings_root.fixed(&row, 38);
    let mut row = Flex::default().row();
    row.set_pad(16);
    label("字号（pt）");
    let font = spin(8., 16., settings.font_size as f64, Action::Font, tx);
    row.fixed(&font, 132);
    label("界面主题");
    let mut theme = Choice::default();
    theme.add_choice("跟随系统|浅色|深色");
    theme.set_value(theme_value(settings.theme));
    style_choice(&mut theme);
    theme.set_callback(move |_| tx.send(Action::Theme));
    row.fixed(&theme, 160);
    row.end();
    settings_root.fixed(&row, 38);
    let mut row = Flex::default().row();
    let caption = label("界面字体");
    row.fixed(&caption, 180);
    let mut family = Choice::default();
    family.add_choice("跟随系统");
    for name in &installed_fonts {
        family.add_choice(&name.replace(['|', '/', '\\', '&'], "_"));
    }
    load_family_choice(&mut family, &settings.font_family, &installed_fonts);
    style_choice(&mut family);
    family.set_callback(move |_| tx.send(Action::Family));
    row.end();
    settings_root.fixed(&row, 38);
    let heading = section("硬件与运行状态");
    settings_root.fixed(&heading, 28);
    let mut row = Flex::default().row();
    row.set_pad(14);
    let mut connection_state = label("");
    connection_state.set_align(Align::Left | Align::Inside | Align::Clip);
    let compatibility = button("DLL 连接…", Action::Compatibility, tx);
    row.fixed(&compatibility, 150);
    row.end();
    settings_root.fixed(&row, 38);
    let mut note = label("返回保留草稿。保存并应用将同时提交当前曲线和设置。");
    note.set_label_color(MUTED);
    note.set_align(Align::Left | Align::Inside | Align::Wrap);
    let mut row = Flex::default().row();
    row.set_pad(12);
    Frame::default();
    let mut back = Button::default().with_label("返回");
    style_button(&mut back, false);
    row.fixed(&back, 108);
    let mut save_settings = button("保存并应用", Action::SaveSettings, tx);
    style_button(&mut save_settings, true);
    row.fixed(&save_settings, 154);
    let mut settings_handle = settings_window.clone();
    back.set_callback(move |_| settings_handle.hide());
    row.end();
    settings_root.fixed(&row, 40);
    settings_root.end();
    settings_window.end();
    settings_window.resizable(&settings_root);
    settings_window.size_range(740, 604, 0, 0);
    settings_window.make_modal(true);
    settings_window.set_callback(|w| w.hide());
    let mut fields = Fields {
        interval,
        history_points,
        transition,
        threshold,
        linear: lin,
        soft,
        take,
        auto,
        autorun,
        close,
        start_to_tray,
        font,
        theme,
        family,
        installed_fonts,
    };
    choice.set_callback(move |_| tx.send(Action::Select));
    let refresh_choices = |c: &mut Choice, s: &Settings, target: &Option<String>| {
        c.clear();
        c.add_choice("Global");
        for p in &s.presets {
            c.add_choice(&p.name.replace(['|', '/', '\\'], "_"));
        }
        let i = target
            .as_ref()
            .and_then(|n| s.presets.iter().position(|p| &p.name == n))
            .map_or(0, |i| i + 1);
        c.set_value(i as i32);
    };
    refresh_choices(&mut choice, &settings, &None);
    apply_font(&mut root.as_group().unwrap(), init_size.max(11));
    apply_font(
        &mut settings_root.as_group().unwrap(),
        settings.font_size * 4 / 3,
    );
    let size_inputs = |size: i32,
                       fields: &mut Fields,
                       choice: &mut Choice,
                       more: &mut MenuButton,
                       numbers: &mut [(Spinner, Spinner, Spinner)]| {
        fields.text_size(size);
        let size = size.min(16);
        choice.set_text_size(size);
        more.set_text_size(size);
        for (n, t, d) in numbers {
            n.set_text_size(size);
            t.set_text_size(size);
            d.set_text_size(size);
        }
    };
    size_inputs(
        settings.font_size * 4 / 3,
        &mut fields,
        &mut choice,
        &mut more,
        &mut numbers,
    );
    win.set_screen_num(app::screen_num_inside((
        window_placement.x,
        window_placement.y,
        window_placement.width,
        window_placement.height,
    )));
    win.force_position(true);
    win.show();
    if window_placement.maximized {
        win.maximize();
    }
    platform::set_window_dark(win.raw_handle() as _, DARK.get().unwrap_or(false));
    let (ntx, nrx) = mpsc::channel();
    let tray = match Tray::start(ntx, worker.tx.clone(), worker.tray_presets.clone()) {
        Ok(t) => Some(t),
        Err(e) => {
            notice.set_label(&format!("托盘不可用：{e}"));
            None
        }
    };
    let (saved_tx, saved_rx) = mpsc::channel::<(Settings, Result<(), String>)>();
    let mut saving = false;
    let mut save_draft = true;
    let mut save_selection: Option<Option<String>> = None;
    let mut store_dirty = false;
    let mut exiting = false;
    let mut exit_after_save = false;
    let mut stopped = false;
    let mut last_snapshot = None;
    let mut force_request_id = 0;
    let mut startup_hide_pending = settings.start_to_tray && !smoke && load_error.is_none();
    let began = Instant::now();
    let mut last_indices = [usize::MAX; 2];
    let mut last_points = [(-1, -1); 2];
    while !stopped {
        app::wait_for(0.05).ok();
        refresh_system_appearance();
        if !smoke {
            let current = window_placement.observe(&win);
            if current != window_placement {
                window_placement = current;
                placement_changed_at = Some(Instant::now());
            }
            if placement_changed_at.is_some_and(|at| at.elapsed() >= Duration::from_millis(500)) {
                placement_changed_at = None;
                if saved_placement != Some(window_placement) {
                    match window_placement.save(&placement_path) {
                        Ok(()) => saved_placement = Some(window_placement),
                        Err(e) => notice.set_label(&format!("未能保存窗口位置：{e}")),
                    }
                }
            }
        }
        while let Ok(e) = nrx.try_recv() {
            match e {
                NativeEvent::Show => {
                    win.show();
                    let _ = win.take_focus();
                }
                NativeEvent::Hide => {
                    settings_window.hide();
                    win.hide();
                }
                NativeEvent::Exit => tx.send(Action::Exit),
            }
        }
        while let Ok(event) = worker.rx.try_recv() {
            match event {
                WorkerEvent::Control(message) => history.borrow_mut().pending.push(message),
                WorkerEvent::Sample(sample) => {
                    history.borrow_mut().push(sample);
                    if win.shown() {
                        for chart in &mut history_canvases {
                            chart.redraw();
                        }
                    }
                }
                WorkerEvent::Snapshot(s) => {
                    let text_size = UI_TEXT_SIZE.get().min(16);
                    let mut header_changed = false;
                    let running_name = format!("运行：{}", s.active.as_deref().unwrap_or("Global"));
                    if running.label() != running_name {
                        running.set_label(&running_name);
                        running.set_tooltip(&running_name);
                        header.fixed(&running, tag_width(&running_name, 22, text_size));
                        header_changed = true;
                    }
                    let dot_color = if s.error.is_some() || s.force {
                        history::TEMP
                    } else if s.mode.contains("接管") || s.mode.contains("软件") {
                        history::DUTY
                    } else {
                        MUTED
                    };
                    if mode_dot.get() != dot_color {
                        mode_dot.set(dot_color);
                        mode.redraw();
                    }
                    let mode_label = format!("{}{}", if demo { "模拟 · " } else { "" }, s.mode);
                    if mode.label() != mode_label {
                        mode.set_label(&mode_label);
                        mode.set_tooltip(&mode_label);
                        header.fixed(&mode, tag_width(&mode_label, 34, text_size));
                        header_changed = true;
                    }
                    if header_changed {
                        header.layout();
                        header.redraw();
                    }
                    if let Some(e) = &s.error {
                        notice.set_label(e)
                    }
                    for (ch, metrics) in readings.iter_mut().enumerate() {
                        let reading = s.sample.as_ref().and_then(|sample| sample.channels.get(ch));
                        let values = [
                            reading.map(|r| r.temperature.to_string()),
                            reading.map(|r| duty_label(r.duty, s.targets.get(ch).copied())),
                            reading.and_then(|r| r.rpm.map(|v| v.to_string())),
                        ];
                        for (metric, value) in metrics.iter_mut().zip(values) {
                            let value = value.as_deref().unwrap_or("—");
                            if metric.label() != value {
                                metric.set_label(value);
                                metric.redraw();
                            }
                        }
                    }
                    if let Some(t) = &tray {
                        t.update(format!(
                            "ClevoFanControl · {}\n{}\n{}",
                            s.mode,
                            channel_summary(&s, 0),
                            channel_summary(&s, 1)
                        ));
                    }
                    {
                        let mut e = editor.borrow_mut();
                        for ch in 0..2 {
                            e.temps[ch] = s
                                .sample
                                .as_ref()
                                .and_then(|s| s.channels.get(ch))
                                .map(|c| c.temperature);
                        }
                    }
                    if win.shown() {
                        for c in &mut canvases {
                            c.redraw();
                        }
                    }
                    if startup_hide_pending {
                        startup_hide_pending = false;
                        if tray.is_some() && s.sample.is_some() && s.error.is_none() {
                            win.hide();
                        }
                    }
                    last_snapshot = Some(s);
                }
                WorkerEvent::ConnectionFailed(error) => {
                    if !exiting && dialogs::connection_failed(&error, &nrx, tx) {
                        win.show();
                        tx.send(Action::Compatibility);
                    }
                }
                WorkerEvent::CoolingDone(request_id) => {
                    if request_id == force_request_id {
                        force_active.set(false);
                        force.set_label("强制冷却 95%");
                        force.redraw();
                        notice.set_label("强制冷却完成，已返回原运行策略。");
                    }
                }
                WorkerEvent::Stopped(result) => {
                    if let Err(e) = result {
                        dialogs::alert(&nrx, tx, &format!("退出时未能恢复自动：{e}"));
                    }
                    stopped = true;
                }
            }
        }
        if let Ok((s, result)) = saved_rx.try_recv() {
            saving = false;
            root.activate();
            match result {
                Ok(()) => {
                    settings = s;
                    if save_draft {
                        editor.borrow_mut().dirty = false;
                    }
                    store_dirty = false;
                    let _ = worker.tx.send(Command::Settings(settings.clone()));
                    if let Some(target) = save_selection.take() {
                        let _ = worker.tx.send(Command::Select(target));
                    }
                    notice.set_label("已保存并应用。");
                    if exit_after_save {
                        exiting = true;
                        let _ = worker.tx.send(Command::Exit);
                    }
                }
                Err(e) => {
                    exit_after_save = false;
                    notice.set_label(&e);
                    dialogs::alert(&nrx, tx, &e);
                }
            }
        }
        if smoke && began.elapsed() > Duration::from_secs(3) && !exiting {
            capture(&mut win, "clevo-fltk-smoke.ppm");
            settings_window.show();
            app::check();
            capture(&mut settings_window, "clevo-settings-smoke.ppm");
            settings_window.hide();
            dialogs::capture_preview(&about_details(last_snapshot.as_ref(), &settings, &path));
            exiting = true;
            let _ = worker.tx.send(Command::Exit);
        }
        while let Some(action) = rx.recv() {
            if exiting {
                continue;
            }
            match action {
                Action::HistoryHeight(height) => requested_history_height = height,
                Action::Settings => {
                    settings_window.set_label(&format!(
                        "设置 · {}",
                        editor.borrow().target.as_deref().unwrap_or("Global")
                    ));
                    settings_window.show();
                    platform::set_window_dark(
                        settings_window.raw_handle() as _,
                        DARK.get().unwrap_or(false),
                    );
                }
                Action::Compatibility => {
                    if let Some(compatibility) =
                        dialogs::compatibility(&settings.compatibility, &worker.tx, &nrx, tx)
                    {
                        settings.compatibility = compatibility;
                        store_dirty = true;
                    }
                }
                Action::SaveSettings => {
                    settings_window.hide();
                    tx.send(Action::Save);
                }
                Action::HistoryPoints => {
                    history
                        .borrow_mut()
                        .set_capacity(fields.history_points.value() as usize);
                    for chart in &mut history_canvases {
                        chart.redraw();
                    }
                }
                Action::Edit => {
                    let mut e = editor.borrow_mut();
                    fields.read(&mut e);
                    e.dirty = true;
                    for canvas in &mut canvases {
                        canvas.redraw();
                    }
                }
                Action::Family => {
                    apply_family(fields.selected_family());
                }
                Action::Theme => {
                    apply_theme(selected_theme(&fields.theme));
                }
                Action::Font => {
                    editor.borrow_mut().dirty = true;
                    let size = fields.font.value() as i32;
                    let text_size = size * 4 / 3;
                    apply_font(&mut root.as_group().unwrap(), text_size.min(16));
                    apply_font(&mut settings_root.as_group().unwrap(), text_size);
                    size_inputs(text_size, &mut fields, &mut choice, &mut more, &mut numbers);
                    let text_size = text_size.min(16);
                    header.fixed(&running, tag_width(&running.label(), 22, text_size));
                    header.fixed(&mode, tag_width(&mode.label(), 34, text_size));
                    header.fixed(&edit_caption, estimate_text_width("编辑：", text_size) + 6);
                    header.fixed(&manager, tag_width("管理预设", 28, text_size));
                    header.fixed(&fields.auto, tag_width("自动匹配预设", 34, text_size));
                    header.fixed(
                        &settings_button,
                        (estimate_text_width("设置", text_size) + 34).max(60),
                    );
                    header.fixed(
                        &about,
                        (estimate_text_width("关于", text_size) + 34).max(60),
                    );
                    header.layout();
                    if size > 12 {
                        let layout = placement::Placement::for_startup(None, size);
                        win.resize(win.x(), win.y(), layout.width, layout.height);
                    }
                    win.redraw();
                }
                Action::Numeric(ch) => {
                    let mut e = editor.borrow_mut();
                    let i = (numbers[ch].0.value() as usize)
                        .saturating_sub(1)
                        .min(e.curve(ch).len() - 1);
                    if i != e.selection[ch] {
                        e.selection[ch] = i;
                    } else {
                        let mut curve = e.curve(ch).clone();
                        curve[i] = Point {
                            temperature: numbers[ch].1.value() as i32,
                            duty: numbers[ch].2.value() as i32,
                        };
                        if config::validate_curve(&curve).is_ok() {
                            *e.curve_mut(ch) = curve;
                            e.dirty = true;
                        } else {
                            notice.set_label("温度必须严格递增；输入已恢复。");
                        }
                    }
                    last_indices[ch] = usize::MAX;
                    canvases[ch].redraw();
                }
                Action::Node(ch, op) => {
                    let mut e = editor.borrow_mut();
                    let i = e.selection[ch];
                    let p = e.curve(ch);
                    if op == 0 {
                        *e.curve_mut(ch) = config::default_curve();
                        e.selection[ch] = 0;
                        e.dirty = true;
                    } else if op < 0 {
                        e.delete_selected(ch);
                    } else if op > 0 && p.len() < 16 {
                        let t = if i + 1 < p.len() {
                            (p[i].temperature + p[i + 1].temperature) / 2
                        } else {
                            p[i].temperature + 5
                        };
                        if t <= 100 && t > p[i].temperature {
                            let duty = linear(p, t);
                            e.curve_mut(ch).insert(
                                i + 1,
                                Point {
                                    temperature: t,
                                    duty,
                                },
                            );
                            e.selection[ch] = i + 1;
                            e.dirty = true;
                        } else {
                            notice.set_label("相邻温度之间没有可插入的整数节点。");
                        }
                    }
                    last_indices[ch] = usize::MAX;
                    canvases[ch].redraw();
                }
                Action::Takeover => {
                    let v = fields.take.value();
                    editor.borrow_mut().draft.take_over = v;
                    editor.borrow_mut().dirty = true;
                    let _ = worker.tx.send(Command::Takeover(v));
                    notice.set_label("接管开关已生效，曲线编辑仍需保存并应用。");
                }
                Action::Force(enabled) => {
                    force_request_id += 1;
                    // A cooling completion may have been handled after this click was queued.
                    force_active.set(enabled);
                    force.set_label(if enabled {
                        "取消强制冷却"
                    } else {
                        "强制冷却 95%"
                    });
                    force.redraw();
                    let _ = worker.tx.send(Command::Force {
                        enabled,
                        request_id: force_request_id,
                    });
                }
                Action::Auto => {
                    settings.auto_switch = fields.auto.value();
                    store_dirty = true;
                    let _ = worker.tx.send(Command::AutoSwitch(settings.auto_switch));
                }
                Action::Save | Action::SavePresets => {
                    if saving {
                        continue;
                    }
                    save_draft = matches!(action, Action::Save);
                    let e = editor.borrow();
                    if save_draft {
                        save_selection = Some(e.target.clone());
                    }
                    let mut candidate = settings.clone();
                    if save_draft {
                        candidate.font_size = fields.font.value() as i32;
                        candidate.history_points = fields.history_points.value() as usize;
                        candidate.theme = selected_theme(&fields.theme);
                        candidate.font_family = fields.selected_family();
                        candidate.auto_run = fields.autorun.value();
                        candidate.close_to_tray = fields.close.value();
                        candidate.start_to_tray = fields.start_to_tray.value();
                        if let Some(name) = &e.target {
                            if let Some(p) = candidate.presets.iter_mut().find(|p| &p.name == name)
                            {
                                p.control = e.draft.clone();
                            } else {
                                notice.set_label("编辑的预设已被删除，请重新选择。");
                                continue;
                            }
                        } else {
                            candidate.global = e.draft.clone();
                        }
                    }
                    drop(e);
                    if let Err(err) = candidate.validate() {
                        dialogs::alert(&nrx, tx, &err);
                        continue;
                    }
                    saving = true;
                    root.deactivate();
                    notice.set_label("正在保存设置…");
                    let result_tx = saved_tx.clone();
                    let p = path.clone();
                    let previous_autorun = settings.auto_run;
                    std::thread::spawn(move || {
                        let changed = candidate.auto_run != previous_autorun;
                        let result = (|| {
                            if save_draft && (changed || candidate.auto_run) {
                                platform::set_autorun(candidate.auto_run)
                                    .map_err(|e| format!("更新登录启动任务失败：{e}"))?;
                            }
                            if let Err(e) = candidate.save(&p) {
                                if save_draft
                                    && changed
                                    && let Err(rollback) = platform::set_autorun(previous_autorun)
                                {
                                    return Err(format!("{e}；自启动回滚失败：{rollback}"));
                                }
                                return Err(e);
                            }
                            Ok(())
                        })();
                        let _ = result_tx.send((candidate, result));
                    });
                }
                Action::Load | Action::Import => {
                    let importing = matches!(action, Action::Import);
                    let loaded = if importing {
                        let mut chooser = dialog::NativeFileChooser::new(
                            dialog::NativeFileChooserType::BrowseFile,
                        );
                        chooser.set_filter("JSON\t*.json");
                        chooser.show();
                        let file = chooser.filename();
                        if !file.is_file() {
                            continue;
                        }
                        config::import_legacy(&file)
                    } else {
                        if (editor.borrow().dirty || fields.appearance_dirty(&settings))
                            && dialogs::confirm(
                                &nrx,
                                tx,
                                "放弃当前未保存编辑并重新加载？",
                                &["取消", "重新加载"],
                            ) != Some(1)
                        {
                            continue;
                        }
                        Settings::load(&path)
                    };
                    let mut loaded = match loaded {
                        Ok(s) => s,
                        Err(e) => {
                            dialogs::alert(&nrx, tx, &e);
                            continue;
                        }
                    };
                    if importing {
                        loaded.compatibility = settings.compatibility.clone();
                        loaded.start_to_tray = settings.start_to_tray;
                    }
                    settings = loaded;
                    {
                        let mut e = editor.borrow_mut();
                        e.draft = settings.global.clone();
                        e.target = None;
                        e.dirty = importing;
                        e.selection = [0, 0];
                    }
                    fields.load(&settings.global);
                    fields.font.set_value(settings.font_size as f64);
                    fields
                        .history_points
                        .set_value(settings.history_points as f64);
                    history.borrow_mut().set_capacity(settings.history_points);
                    fields.text_size(settings.font_size * 4 / 3);
                    apply_font(&mut root.as_group().unwrap(), settings.font_size * 4 / 3);
                    apply_font(
                        &mut settings_root.as_group().unwrap(),
                        settings.font_size * 4 / 3,
                    );
                    fields.theme.set_value(theme_value(settings.theme));
                    apply_theme(settings.theme);
                    load_family_choice(
                        &mut fields.family,
                        &settings.font_family,
                        &fields.installed_fonts,
                    );
                    apply_family(settings.font_family.clone());
                    fields.autorun.set_value(settings.auto_run);
                    fields.close.set_value(settings.close_to_tray);
                    fields.start_to_tray.set_value(settings.start_to_tray);
                    fields.auto.set_value(settings.auto_switch);
                    if importing {
                        notice.set_label(
                            "已导入草稿；接管、强冷、自启动与自动规则均未启用。保存后生效。",
                        );
                    } else {
                        let _ = worker.tx.send(Command::Settings(settings.clone()));
                        let _ = worker.tx.send(Command::Select(None));
                    }
                    refresh_choices(&mut choice, &settings, &None);
                }
                Action::Global | Action::Select => {
                    if editor.borrow().dirty
                        && dialogs::confirm(
                            &nrx,
                            tx,
                            "切换编辑对象将放弃当前草稿。",
                            &["取消", "切换"],
                        ) != Some(1)
                    {
                        refresh_choices(&mut choice, &settings, &editor.borrow().target);
                        continue;
                    }
                    let preset = if matches!(action, Action::Global) {
                        None
                    } else {
                        settings.presets.get((choice.value() - 1) as usize)
                    };
                    let target = preset.map(|p| p.name.clone());
                    let cfg = preset.map_or(&settings.global, |p| &p.control);
                    {
                        let mut e = editor.borrow_mut();
                        e.target = target.clone();
                        e.draft = cfg.clone();
                        e.selection = [0, 0];
                        e.dirty = false;
                    }
                    fields.load(cfg);
                    refresh_choices(&mut choice, &settings, &target);
                    let _ = worker.tx.send(Command::Select(target));
                }
                Action::Presets => {
                    let draft = editor.borrow().draft.clone();
                    if let Some((s, use_name)) = preset_manager(settings.clone(), draft, &nrx, tx) {
                        settings = s;
                        {
                            let mut e = editor.borrow_mut();
                            if e.target.as_ref().is_some_and(|name| {
                                !settings.presets.iter().any(|p| &p.name == name)
                            }) {
                                e.target = None;
                                e.draft = settings.global.clone();
                                e.selection = [0, 0];
                                fields.load(&e.draft);
                            }
                        }
                        store_dirty = true;
                        refresh_choices(&mut choice, &settings, &editor.borrow().target);
                        save_selection = use_name.map(Some);
                        tx.send(Action::SavePresets);
                    }
                }
                Action::Retry => {
                    let _ = worker.tx.send(Command::Retry);
                    notice.set_label("正在重新连接…");
                }
                Action::About => {
                    let details = about_details(last_snapshot.as_ref(), &settings, &path);
                    dialogs::about(&details, &nrx, tx);
                }
                Action::Close if fields.close.value() && tray.is_some() => win.hide(),
                Action::Close | Action::Exit => {
                    settings_window.hide();
                    if saving {
                        notice.set_label("请等待保存完成再退出。");
                        continue;
                    }
                    if editor.borrow().dirty || store_dirty || fields.appearance_dirty(&settings) {
                        match dialogs::confirm(
                            &nrx,
                            tx,
                            "有未保存修改。",
                            &["取消", "保存后退出", "不保存退出"],
                        ) {
                            Some(1) => {
                                exit_after_save = true;
                                tx.send(Action::Save);
                                continue;
                            }
                            Some(2) => {}
                            _ => continue,
                        }
                    }
                    exiting = true;
                    notice.set_label("正在恢复固件自动并退出…");
                    let _ = worker.tx.send(Command::Exit);
                }
            }
        }
        {
            let e = editor.borrow();
            if settings_window.shown() || smoke {
                let edited = format!("编辑：{}", e.target.as_deref().unwrap_or("Global"));
                let status = format!("{}  ·  {} 个预设", mode.label(), settings.presets.len());
                let span = sampling_summary(
                    fields.history_points.value() as usize,
                    fields.interval.value() as i32,
                );
                for (item, text) in [
                    (&mut active_profile, running.label()),
                    (&mut edited_profile, edited),
                    (&mut connection_state, status),
                    (&mut sampling_note, span),
                ] {
                    if item.label() != text {
                        item.set_label(&text);
                        item.set_tooltip(&text);
                    }
                }
            }
            let available = canvases[0].h() + history_canvases[0].h();
            let height = history_height(requested_history_height, available);
            for (channel, chart) in channels.iter_mut().zip(&history_canvases) {
                if chart.h() != height {
                    channel.fixed(chart, height);
                    channel.layout();
                    channel.redraw();
                }
            }
            let dirty = e.dirty || store_dirty || fields.appearance_dirty(&settings);
            let draft_label = if dirty { "草稿未应用" } else { "" };
            if draft_status.label() != draft_label {
                draft_status.set_label(draft_label);
                draft_status.redraw();
                for detail in &mut curve_details {
                    detail.set_label(if dirty {
                        "草稿未应用 · 温度 °C → 占空比 %"
                    } else {
                        "温度 °C → 占空比 %"
                    });
                    detail.set_label_color(if dirty { DRAFT } else { MUTED });
                    detail.redraw();
                }
            }
            let title = format!("ClevoFanControl{}", if demo { " · 演示" } else { "" });
            if win.label() != title {
                win.set_label(&title);
            }
            for ch in 0..2 {
                let i = e.selection[ch];
                let p = &e.curve(ch)[i];
                if last_indices[ch] != i || last_points[ch] != (p.temperature, p.duty) {
                    numbers[ch].0.set_value((i + 1) as f64);
                    numbers[ch].1.set_value(p.temperature as f64);
                    numbers[ch].2.set_value(p.duty as f64);
                    last_points[ch] = (p.temperature, p.duty);
                }
                last_indices[ch] = i;
            }
        }
    }
    worker.join();
    if !smoke && saved_placement != Some(window_placement) {
        let _ = window_placement.save(&placement_path);
    }
    drop(tray);
    settings_window.hide();
    win.hide();
}

fn preset_manager(
    mut settings: Settings,
    draft: ControlConfig,
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
) -> Option<(Settings, Option<String>)> {
    let (tx, rx) = mpsc::channel::<i32>();
    let mut w = Window::default()
        .with_size(740, 530)
        .with_label("预设 · 从上到下匹配，第一个命中生效")
        .center_screen();
    w.set_color(PAPER);
    let mut col = Flex::default_fill().column();
    col.set_margin(20);
    col.set_pad(12);
    let mut list = HoldBrowser::default();
    list.set_format_char('\0');
    list.set_color(SURFACE);
    list.set_label_color(INK);
    list.set_selection_color(ACCENT);
    list.set_text_size(settings.font_size * 4 / 3);
    let t = tx.clone();
    list.set_callback(move |_| {
        let _ = t.send(10);
    });
    let mut row = Flex::default().row();
    label("名称");
    let mut name = Input::default();
    name.set_color(SURFACE);
    name.set_text_color(INK);
    name.set_selection_color(ACCENT);
    row.fixed(&name, 520);
    row.end();
    col.fixed(&row, 34);
    let mut row = Flex::default().row();
    label("进程文件名规则");
    let mut rule = Input::default();
    rule.set_color(SURFACE);
    rule.set_text_color(INK);
    rule.set_selection_color(ACCENT);
    name.set_text_size(settings.font_size * 4 / 3);
    rule.set_text_size(settings.font_size * 4 / 3);
    row.fixed(&rule, 520);
    row.end();
    col.fixed(&row, 34);
    let mut row = Flex::default().row();
    label("供电条件");
    let mut power = Choice::default();
    style_choice(&mut power);
    power.add_choice("任意电源|插电|电池");
    power.set_value(0);
    power.set_text_size(settings.font_size * 4 / 3);
    row.fixed(&power, 520);
    row.end();
    col.fixed(&row, 34);
    let mut row = Flex::default().row();
    row.set_pad(6);
    for (i, s) in ["从当前草稿新建", "保存规则", "删除", "上移", "下移"]
        .iter()
        .enumerate()
    {
        let mut b = Button::default().with_label(s);
        style_button(&mut b, i == 0);
        let t = tx.clone();
        b.set_callback(move |_| {
            let _ = t.send(i as i32);
        });
    }
    row.end();
    col.fixed(&row, 36);
    let note = label("进程和电源条件同时命中时生效。仅按电源切换时，进程规则填 *。");
    col.fixed(&note, 26);
    let mut row = Flex::default().row();
    row.set_pad(10);
    for (i, s) in ["使用选中项", "确定", "取消"].iter().enumerate() {
        let mut b = Button::default().with_label(s);
        style_button(&mut b, i == 0);
        let t = tx.clone();
        b.set_callback(move |_| {
            let _ = t.send(5 + i as i32);
        });
    }
    row.end();
    col.fixed(&row, 36);
    col.end();
    w.end();
    w.resizable(&col);
    w.size_range(740, 530, 0, 0);
    w.make_modal(true);
    let t = tx.clone();
    w.set_callback(move |_| {
        let _ = t.send(7);
    });
    apply_font(&mut col.as_group().unwrap(), settings.font_size * 4 / 3);
    w.show();
    platform::set_window_dark(w.raw_handle() as _, DARK.get().unwrap_or(false));
    let refresh = |list: &mut HoldBrowser, s: &Settings, i: i32| {
        list.clear();
        for p in &s.presets {
            let source = match p.power_source {
                None => "任意电源",
                Some(PowerSource::Ac) => "插电",
                Some(PowerSource::Battery) => "电池",
            };
            list.add(&format!(
                "{}    [{} · {}]",
                p.name, p.process_pattern, source
            ));
        }
        list.select(i.min(s.presets.len() as i32));
    };
    refresh(&mut list, &settings, 1);
    let _ = tx.send(10);
    while w.shown() {
        app::wait_for(0.05).ok();
        refresh_system_appearance();
        while let Ok(e) = native.try_recv() {
            match e {
                NativeEvent::Exit => {
                    w.hide();
                    parent.send(Action::Exit);
                    return None;
                }
                NativeEvent::Show => w.show(),
                _ => {}
            }
        }
        if let Ok(a) = rx.try_recv() {
            let i = list.value().saturating_sub(1) as usize;
            match a {
                0 => {
                    if settings.presets.len() >= 32 {
                        dialogs::alert(native, parent, "最多 32 个预设");
                        continue;
                    }
                    let mut n = 1;
                    while settings
                        .presets
                        .iter()
                        .any(|p| p.name == format!("Preset {n}"))
                    {
                        n += 1;
                    }
                    settings.presets.push(Preset {
                        name: format!("Preset {n}"),
                        process_pattern: "*".into(),
                        power_source: None,
                        control: draft.clone(),
                    });
                    refresh(&mut list, &settings, settings.presets.len() as i32);
                    let _ = tx.send(10);
                }
                1 | 5 | 6 => {
                    if i < settings.presets.len() {
                        let old = settings.presets[i].clone();
                        settings.presets[i].name = name.value();
                        settings.presets[i].process_pattern = rule.value();
                        settings.presets[i].power_source = match power.value() {
                            1 => Some(PowerSource::Ac),
                            2 => Some(PowerSource::Battery),
                            _ => None,
                        };
                        if let Err(e) = settings.validate() {
                            settings.presets[i] = old;
                            dialogs::alert(native, parent, &e);
                            continue;
                        }
                    }
                    if a == 1 {
                        refresh(&mut list, &settings, (i + 1) as i32)
                    } else {
                        let selected = if a == 5 {
                            settings.presets.get(i).map(|p| p.name.clone())
                        } else {
                            None
                        };
                        w.hide();
                        return Some((settings, selected));
                    }
                }
                2 => {
                    if i < settings.presets.len() {
                        settings.presets.remove(i);
                        refresh(
                            &mut list,
                            &settings,
                            ((i + 1).min(settings.presets.len())) as i32,
                        );
                        let _ = tx.send(10);
                    }
                }
                3 | 4 => {
                    let j = if a == 3 { i.saturating_sub(1) } else { i + 1 };
                    if i < settings.presets.len() && j < settings.presets.len() {
                        settings.presets.swap(i, j);
                        refresh(&mut list, &settings, (j + 1) as i32);
                        let _ = tx.send(10);
                    }
                }
                7 => {
                    w.hide();
                    return None;
                }
                10 => {
                    if let Some(p) = settings.presets.get(i) {
                        name.set_value(&p.name);
                        rule.set_value(&p.process_pattern);
                        power.set_value(match p.power_source {
                            None => 0,
                            Some(PowerSource::Ac) => 1,
                            Some(PowerSource::Battery) => 2,
                        });
                    } else {
                        name.set_value("");
                        rule.set_value("");
                        power.set_value(0);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_hit_chooses_the_nearest_node_and_preserves_its_value() {
        let plot = CurvePlot {
            left: 45,
            top: 20,
            width: 347,
            height: 220,
        };
        let points = [
            Point {
                temperature: 60,
                duty: 43,
            },
            Point {
                temperature: 61,
                duty: 43,
            },
        ];
        let x = plot.x(61);
        let y = plot.y(43);
        assert_eq!(plot.node_at(&points, x, y), Some(1));
        assert_eq!(plot.point(x, y), (61, 43));
        assert_eq!(plot.node_at(&points, x, y + 12), None);

        let compact = CurvePlot {
            left: 44,
            top: 24,
            width: 390,
            height: 120,
        };
        for temp in 30..=100 {
            for duty in (0..=100).step_by(5) {
                assert_eq!(
                    compact.point(compact.x(temp), compact.y(duty)),
                    (temp, duty)
                );
            }
        }
    }

    #[test]
    fn sampling_span_counts_intervals_between_points() {
        assert!(sampling_summary(60, 1000).contains("59.0 秒"));
        assert!(sampling_summary(10, 200).contains("1.8 秒"));
    }

    #[test]
    fn chart_split_keeps_both_plots_usable() {
        assert_eq!(history_height(162, 460), 162);
        assert_eq!(history_height(-20, 460), 122);
        assert_eq!(history_height(800, 460), 290);
        assert_eq!(history_height(290, 340), 170);
    }

    #[test]
    fn duty_label_shows_actual_before_a_different_target() {
        assert_eq!(duty_label(40, Some(40)), "40");
        assert_eq!(duty_label(40, Some(100)), "40 -> 100");
        assert_eq!(duty_label(80, Some(35)), "80 -> 35");
        assert_eq!(duty_label(40, None), "40");
    }

    #[test]
    fn existing_widgets_follow_palette_and_font_changes() {
        let _app = app::App::default();
        let mut reading = metric("温度", "°C", history::TEMP, false);
        reading.set_label("56");
        assert_eq!(reading.label(), "56");
        assert_eq!(reading.label_type(), LabelType::None);
        let mut widget = Frame::default();
        widget.set_color(SURFACE);
        widget.set_label_color(INK);
        apply_theme(Theme::Light);
        assert_eq!(widget.color().to_rgb(), (255, 255, 255));
        assert_eq!(widget.label_color().to_rgb(), (32, 42, 56));
        apply_theme(Theme::Dark);
        assert_eq!(widget.color().to_rgb(), (39, 39, 39));
        assert_eq!(widget.label_color().to_rgb(), (233, 233, 233));
        apply_theme(Theme::Light);
        assert_eq!(widget.color().to_rgb(), (255, 255, 255));
        apply_theme(Theme::System);
        assert_eq!(DARK.get(), Some(platform::system_dark_mode()));
        apply_family(Some("Arial".into()));
        assert_eq!(
            APPLIED_FONT.with_borrow(Clone::clone).as_deref(),
            Some("Arial")
        );
        apply_family(None);
        dialogs::verify_dialog_contract();
        if let Some(system) = platform::system_font_family() {
            assert_eq!(APPLIED_FONT.with_borrow(Clone::clone), Some(system));
        }
    }
}
