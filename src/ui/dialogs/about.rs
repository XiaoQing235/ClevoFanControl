use super::*;
use std::path::Path;

const TITLE: &str = "关于 ClevoFanControl";
const BUILD: &str = concat!(
    "v",
    env!("CARGO_PKG_VERSION"),
    "   ·   Windows x64   ·   Rust / FLTK   ·   ",
    env!("CARGO_PKG_LICENSE")
);

fn cell(text: &str, size: i32, color: Color, bold: bool) -> Frame {
    let mut item = label(text);
    item.set_label_size(size);
    item.set_label_color(color);
    item.set_align(Align::Inside | Align::Left | Align::Clip);
    if bold {
        item.set_label_font(Font::HelveticaBold);
    }
    item
}

fn diagnostics_row(column: &mut Flex, name: &str, value: &str, size: i32, color: Color) {
    let mut row = Flex::default().row();
    row.set_pad(12);
    let caption = cell(name, size, MUTED, false);
    row.fixed(&caption, 90);
    let mut field = cell(value, size.min(14), color, false);
    field.set_tooltip(value);
    if name == "硬件连接" || name == "配置文件" {
        field.set_label_type(LabelType::None);
        field.draw(|w| {
            draw::set_font(w.label_font(), w.label_size());
            draw::set_draw_color(w.label_color());
            let mut text = w.label();
            if draw::measure(&text, false).0 > w.w() {
                let mut suffix = text.as_str();
                let space = w.w() - draw::measure("…", false).0;
                while let Some((_, rest)) = suffix.split_once(['\\', '/']) {
                    suffix = rest;
                    if draw::measure(suffix, false).0 <= space {
                        break;
                    }
                }
                text = format!("…{suffix}");
            }
            draw::draw_text2(&text, w.x(), w.y(), w.w(), w.h(), w.align());
        });
    }
    let mut copy = Button::default().with_label("\u{e8c8}");
    copy.set_label_font(Font::Symbol);
    copy.set_label_size(14);
    copy.set_tooltip(&format!("复制{name}"));
    style_button(&mut copy, false);
    copy.set_frame(FrameType::FlatBox);
    copy.set_label_color(MUTED);
    let value = value.to_owned();
    copy.set_callback(move |b| {
        app::copy(&value);
        b.set_label("\u{e73e}");
    });
    row.fixed(&copy, 32);
    row.end();
    column.fixed(&row, 32);
}

fn fan_table(snapshot: Option<&Snapshot>, size: i32, report: &mut String) -> Flex {
    let mut table = Flex::default().column();
    table.set_frame(FrameType::FlatBox);
    table.set_color(SURFACE);
    table.set_margins(14, 6, 14, 6);
    table.set_pad(0);
    let columns = Flex::default().row();
    let captions = [
        "通道",
        "温度",
        "实际转速",
        "实际占空比",
        "目标占空比",
        "节点",
    ];
    report.push_str(&captions.join("\t"));
    report.push('\n');
    for caption in captions {
        cell(caption, size - 1, MUTED, false);
    }
    columns.end();
    table.fixed(&columns, 26);
    divider(&mut table);
    for (ch, name) in CHANNELS.iter().enumerate() {
        let row = Flex::default().row();
        let reading = snapshot
            .and_then(|s| s.sample.as_ref())
            .and_then(|s| s.channels.get(ch));
        let temp = reading.map(|r| format!("{} °C", r.temperature));
        let rpm = reading.and_then(|r| r.rpm).map(|r| format!("{r} RPM"));
        let duty = reading.map(|r| format!("{} %", r.duty));
        let target = snapshot
            .and_then(|s| s.targets.get(ch))
            .map(|t| format!("{t} %"));
        let level = snapshot
            .and_then(|s| s.levels.get(ch))
            .map(usize::to_string);
        cell(name, size, INK, true);
        report.push_str(name);
        for (value, color) in [
            (temp, history::TEMP),
            (rpm, history::RPM),
            (duty, history::DUTY),
            (target, INK),
            (level, INK),
        ] {
            let text = value.as_deref().unwrap_or("—");
            cell(text, size, color, false);
            report.push('\t');
            report.push_str(text);
        }
        row.end();
        report.push('\n');
    }
    table.end();
    table
}

mod environment;

fn tab(title: &str, size: i32, selected: Rc<Cell<usize>>, index: usize) -> Button {
    let mut button = Button::default().with_label(title);
    button.set_frame(FrameType::NoBox);
    button.set_label_type(LabelType::None);
    let hover = track_hover(&mut button, true);
    button.draw(move |b| {
        let active = selected.get() == index;
        let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
        draw::draw_rect_fill(x, y, w, h, if hover.get() { BTN_SURFACE } else { SURFACE });
        draw::set_font(
            if active {
                Font::HelveticaBold
            } else {
                Font::Helvetica
            },
            size,
        );
        draw::set_draw_color(if active { CURVE } else { INK });
        draw::draw_text2(&b.label(), x, y, w, h, Align::Center | Align::Inside);
        if active {
            draw::draw_rect_fill(x + 12, y + h - 3, w - 24, 3, CURVE);
        }
        if b.has_focus() {
            draw_focus_ring(x, y, w, h);
        }
    });
    button
}

fn link(title: &str, url: String, size: i32) -> Button {
    let mut b = Button::default().with_label(&format!("{title}  ↗"));
    b.set_tooltip(&url);
    b.set_frame(FrameType::FlatBox);
    b.set_color(PAPER);
    b.set_label_size(size);
    b.set_label_color(CURVE);
    b.set_align(Align::Left | Align::Inside | Align::Clip);
    b.handle(|b, event| {
        match event {
            Event::Enter => b.set_color(SURFACE),
            Event::Leave => b.set_color(PAPER),
            _ => {}
        }
        false
    });
    b.set_callback(move |_| {
        if fltk::utils::open_uri(&url).is_err() {
            dialog::alert_default(&format!("无法打开浏览器。\n{url}"));
        }
    });
    b
}

fn project_page(size: i32) {
    let mut page = Flex::default_fill().column();
    page.set_margins(22, 12, 22, 12);
    page.set_pad(3);
    let repo = "https://github.com/XiaoQing235/ClevoFanControl";
    let mut author = Flex::default().row();
    let caption = cell("开发者", size, MUTED, false);
    author.fixed(&caption, 82);
    link("XiaoQing235", "https://github.com/XiaoQing235".into(), size);
    cell("本项目由 AI 协助开发", size - 1, MUTED, false);
    author.end();
    page.fixed(&author, 34);
    divider(&mut page);
    for (heading, links) in [
        (
            "项目与支持",
            [
                ("GitHub 仓库", repo.to_owned()),
                ("使用文档", format!("{repo}#readme")),
                ("版本发布", format!("{repo}/releases")),
                ("问题反馈", format!("{repo}/issues")),
            ],
        ),
        (
            "许可与贡献",
            [
                ("Apache-2.0", format!("{repo}/blob/main/LICENSE")),
                (
                    "第三方声明",
                    format!("{repo}/blob/main/THIRD_PARTY_NOTICES.md"),
                ),
                ("贡献者", format!("{repo}/graphs/contributors")),
                ("提交记录", format!("{repo}/commits/main/")),
            ],
        ),
        (
            "技术与致谢",
            [
                ("Rust", "https://www.rust-lang.org/".into()),
                ("FLTK", "https://www.fltk.org/".into()),
                ("fltk-rs", "https://github.com/fltk-rs/fltk-rs".into()),
                (
                    "myfancontrol",
                    "https://github.com/wangsihan158/myfancontrol".into(),
                ),
            ],
        ),
    ] {
        let heading = cell(heading, size + 1, INK, true);
        page.fixed(&heading, 30);
        let row = Flex::default().row();
        for (name, url) in links {
            link(name, url, size);
        }
        row.end();
    }
    page.end();
}

fn environment_page(size: i32, report: &mut String) {
    let mut page = Flex::default_fill().column();
    page.set_margins(22, 12, 22, 12);
    page.set_pad(4);
    let heading = cell("本机环境", size + 1, INK, true);
    page.fixed(&heading, 28);
    report.push_str("\n\n本机环境");
    for (name, value) in environment::rows() {
        diagnostics_row(&mut page, name, &value, size, INK);
        report.push_str(&format!("\n{name}\t{value}"));
    }
    divider(&mut page);
    let note = cell(
        "环境信息仅在本机读取。分享诊断信息前，请检查其中的文件路径和设备信息。",
        size - 1,
        MUTED,
        false,
    );
    page.fixed(&note, 28);
    Frame::default();
    page.end();
}

fn tips_page(size: i32) {
    let mut page = Flex::default_fill().column();
    page.set_margins(22, 12, 22, 12);
    page.set_pad(2);
    for (title, detail) in [
        (
            "单节点曲线",
            "只有一个节点时，目标占空比固定。温度升高时，目标值也不会随之提高。",
        ),
        (
            "软件接管与草稿",
            "接管开关立即生效。未保存的曲线和设置仍是草稿，运行预设以标题栏为准。",
        ),
        (
            "强制冷却",
            "临时以 95% 占空比运行，所有通道温度都低于阈值后结束。",
        ),
        (
            "后台运行",
            "关闭到托盘后仍会调速。正常退出会尝试交还固件控制，强制结束进程可能无法恢复。",
        ),
    ] {
        let title = cell(title, size + 1, INK, true);
        page.fixed(&title, 26);
        let mut detail = cell(detail, size.min(15), MUTED, false);
        detail.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap | Align::Clip);
    }
    page.end();
}

pub(super) fn view(snapshot: Option<&Snapshot>, settings: &Settings, path: &Path) -> DialogView {
    let (_, _, screen_w, screen_h) = app::screen_work_area(0);
    let size = UI_TEXT_SIZE.get().clamp(11, 16);
    let profile = snapshot.map_or("—", |s| s.active.as_deref().unwrap_or("Global"));
    let mode = snapshot.map_or("等待采样", |s| s.mode.as_str());
    let control = snapshot.and_then(|s| match &s.active {
        Some(name) => settings
            .presets
            .iter()
            .find(|p| p.name == *name)
            .map(|p| &p.control),
        None => Some(&settings.global),
    });
    let interval = control.map_or_else(
        || "—".into(),
        |c| format!("{:.0} ms", c.update_interval * 1000.),
    );
    let capacity = format!("{} 点", settings.history_points);
    let count = format!("{} 个", settings.presets.len());
    let error = snapshot.and_then(|s| s.error.as_deref());
    let hardware = snapshot
        .map(|s| s.description.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("尚未连接");
    let (source, digest) = match hardware.split_once("\nSHA-256 ") {
        Some((source, digest)) => (source, Some(digest)),
        None => (hardware, None),
    };
    let width = (760 + (size - 13).max(0) * 24).min(screen_w - 40);
    let preferred = 572 + (digest.is_some() as i32 + error.is_some() as i32) * 36;
    let height = preferred.min(screen_h - 64);
    let compact = height < preferred;
    let mut window = Window::default()
        .with_size(width, height)
        .with_label(TITLE)
        .center_screen();
    window.set_color(PAPER);
    let mut root = Flex::default_fill().column();
    root.set_pad(0);

    let mut header = Flex::default().row();
    header.set_frame(FrameType::FlatBox);
    header.set_color(SURFACE);
    let padding = if compact { 8 } else { 20 };
    header.set_margins(20, padding, 20, padding);
    header.set_pad(16);
    let mut icon = Frame::default();
    if let Ok(mut logo) =
        fltk::image::PngImage::from_data(include_bytes!("../../../assets/Fan.png"))
    {
        window.set_icon(Some(logo.clone()));
        logo.scale(52, 52, true, true);
        icon.set_image(Some(logo));
    }
    header.fixed(&icon, 54);
    let mut identity = Flex::default().column();
    identity.set_pad(0);
    cell("ClevoFanControl", size + 10, INK, true);
    let build = cell(BUILD, size.min(14), MUTED, false);
    identity.fixed(&build, 23);
    identity.end();
    let state_color = if error.is_some() || snapshot.is_some_and(|s| s.force) {
        history::TEMP
    } else if snapshot.is_some_and(|s| s.sample.is_some()) {
        history::DUTY
    } else {
        MUTED
    };
    let mut state = status_tag(mode, Some(Rc::new(Cell::new(state_color))), INK);
    state.set_label_size(size);
    state.set_tooltip(mode);
    header.fixed(&state, 138);
    header.end();
    root.fixed(&header, if compact { 74 } else { 98 });
    let mut tabs = Flex::default().row();
    tabs.set_frame(FrameType::FlatBox);
    tabs.set_color(SURFACE);
    tabs.set_pad(0);
    let selected = Rc::new(Cell::new(0));
    let mut buttons = ["运行概览", "项目与开发者", "环境信息", "使用提示"]
        .map(|name| tab(name, size, selected.clone(), tabs.children() as usize));
    tabs.end();
    root.fixed(&tabs, 42);
    divider(&mut root);

    let mut pages = fltk::group::Wizard::default().with_size(width, height - 200);
    pages.set_frame(FrameType::FlatBox);
    pages.set_color(PAPER);
    let mut body = Flex::default_fill().column();
    let margin = if compact { 6 } else { 22 };
    body.set_margins(22, margin, 22, margin);
    body.set_pad(if compact { 0 } else { 4 });
    let mut stats = Flex::default().row();
    stats.set_pad(22);
    for (caption, value) in [
        ("运行预设", profile),
        ("采样间隔", &interval),
        ("历史容量", &capacity),
        ("预设数量", &count),
    ] {
        let mut stat = Flex::default().column();
        stat.set_pad(0);
        let title = cell(caption, size, MUTED, false);
        stat.fixed(&title, 21);
        cell(value, size + 3, INK, true).set_tooltip(value);
        stat.end();
    }
    stats.end();
    body.fixed(&stats, 52);
    let mut report = format!(
        "{TITLE}\n{BUILD}\n\n运行配置    {profile}    ·    {mode}\n采样间隔    {interval}    ·    历史容量 {capacity}    ·    预设 {count}\n\n风扇快照\n"
    );
    let heading = cell("风扇快照", size + 1, INK, true);
    body.fixed(&heading, if compact { 26 } else { 36 });
    let table = fan_table(snapshot, size, &mut report);
    body.fixed(&table, if compact { 96 } else { 110 });
    let title = cell("连接与文件", size + 1, INK, true);
    body.fixed(&title, if compact { 26 } else { 36 });
    if let Some(error) = error {
        diagnostics_row(&mut body, "当前异常", error, size, history::TEMP);
        report.push_str(&format!("\n当前异常    {error}\n"));
    }
    diagnostics_row(&mut body, "硬件连接", source, size, INK);
    if let Some(hash) = digest {
        diagnostics_row(&mut body, "SHA-256", hash, size, MUTED);
    }
    let config = path.display().to_string();
    diagnostics_row(&mut body, "配置文件", &config, size, INK);
    report.push_str(&format!("\n硬件连接\n{hardware}\n\n配置文件\n{config}"));
    Frame::default();
    body.end();
    project_page(size);
    environment_page(size, &mut report);
    tips_page(size);
    pages.end();
    pages.set_current_widget(&body);
    for (index, button) in buttons.iter_mut().enumerate() {
        let mut pages = pages.clone();
        let mut tabs = tabs.clone();
        let selected = selected.clone();
        button.set_callback(move |b| {
            let _ = b.take_focus();
            let page = pages.child(index as i32).unwrap();
            pages.set_current_widget(&page);
            selected.set(index);
            tabs.redraw();
        });
    }
    divider(&mut root);
    let mut footer = Flex::default().row();
    footer.set_margins(22, 12, 22, 12);
    let mut copy = Button::default().with_label("复制全部信息");
    style_button(&mut copy, false);
    copy.set_label_size(size);
    copy.set_tooltip("包含运行快照、完整硬件与配置路径、本机环境信息");
    copy.set_callback(move |b| {
        app::copy(&report);
        b.set_label("已复制");
    });
    footer.fixed(&copy, 136);
    Frame::default();
    let mut close = Button::default().with_label("关闭");
    style_button(&mut close, true);
    close.set_label_size(size);
    close.set_shortcut(Shortcut::None | Key::Enter);
    let mut handle = window.clone();
    close.set_callback(move |_| handle.hide());
    footer.fixed(&close, 102);
    footer.end();
    root.fixed(&footer, 60);
    root.end();
    window.end();
    window.set_callback(|w| w.hide());
    window.make_modal(true);
    window.resizable(&root);
    window.size_range(width.min(680), height, 0, 0);
    DialogView {
        window,
        result: Rc::new(Cell::new(None)),
    }
}
