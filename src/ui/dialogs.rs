// Hallmark · bounded native dialogs; shared Cobalt tokens and system font.
use super::*;
mod about;
use fltk::text::{TextBuffer, TextDisplay, WrapMode};

fn dialog_text(text: &str) -> (TextDisplay, TextBuffer) {
    let mut display = TextDisplay::default();
    display.set_frame(FrameType::NoBox);
    display.set_color(PAPER);
    display.set_text_color(INK);
    display.set_text_font(Font::Helvetica);
    display.set_text_size(UI_TEXT_SIZE.get());
    display.wrap_mode(WrapMode::AtBounds, 0);
    let mut buffer = TextBuffer::default();
    buffer.set_text(text);
    display.set_buffer(buffer.clone());
    (display, buffer)
}

fn handle_native(
    window: &mut Window,
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
) {
    while let Ok(event) = native.try_recv() {
        match event {
            NativeEvent::Exit => {
                parent.send(Action::Exit);
                window.hide();
            }
            NativeEvent::Show => window.show(),
            NativeEvent::Hide => {}
        }
    }
}

pub(super) fn compatibility(
    initial: &config::CompatibilityConfig,
    worker: &mpsc::Sender<Command>,
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
) -> Option<config::CompatibilityConfig> {
    let size = UI_TEXT_SIZE.get();
    let mut window = Window::default()
        .with_size(780, 460)
        .with_label("DLL 连接")
        .center_screen();
    window.set_color(PAPER);
    let mut column = Flex::default_fill().column();
    column.set_margin(24);
    column.set_pad(12);
    let caption = label("自定义 DLL 路径（留空时自动查找）");
    column.fixed(&caption, 28);
    let mut row = Flex::default().row();
    row.set_pad(12);
    let mut dll = Input::default();
    if let Some(path) = &initial.dll_path {
        dll.set_value(&path.to_string_lossy());
    }
    dll.set_color(SURFACE);
    dll.set_text_size(size);
    let mut browse = Button::default().with_label("浏览…");
    style_button(&mut browse, false);
    row.fixed(&browse, 96);
    let mut dll_input = dll.clone();
    browse.set_callback(move |_| {
        let mut chooser = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseFile);
        chooser.set_title("选择厂商 DLL");
        chooser.set_filter("DLL\t*.dll");
        chooser.show();
        let path = chooser.filename();
        if !path.as_os_str().is_empty() {
            dll_input.set_value(&path.to_string_lossy());
        }
    });
    row.end();
    column.fixed(&row, 42);
    let (_, mut message_buffer) = dialog_text(
        "请选择本机厂商的 InsydeDCHU.dll，或留空让程序自动查找。\n\
         「测试连接」会读取风扇遥测。通过后点「确定」，回到主界面「保存并应用」，再选「更多 → 重试连接」。",
    );
    let mut row = Flex::default().row();
    row.set_pad(12);
    let mut test = Button::default().with_label("测试连接");
    style_button(&mut test, false);
    row.fixed(&test, 136);
    let pending = Rc::new(RefCell::new(None));
    let test_pending = pending.clone();
    let mut test_message = message_buffer.clone();
    let test_path = dll.clone();
    let worker = worker.clone();
    let read_config = |input: &Input| {
        let value = input.value();
        let path = value.trim();
        config::CompatibilityConfig {
            dll_path: (!path.is_empty()).then(|| PathBuf::from(path)),
        }
    };
    test.set_callback(move |button| {
        let (tx, rx) = mpsc::channel();
        if worker
            .send(Command::TestConnection(read_config(&test_path), tx))
            .is_ok()
        {
            *test_pending.borrow_mut() = Some(rx);
            test_message.set_text("正在读取风扇遥测…");
            button.deactivate();
        } else {
            test_message.set_text("后台控制线程不可用。");
        }
    });
    Frame::default();
    let mut cancel = Button::default().with_label("取消");
    style_button(&mut cancel, false);
    row.fixed(&cancel, 112);
    let mut cancel_window = window.clone();
    cancel.set_callback(move |_| cancel_window.hide());
    let mut accept = Button::default().with_label("确定");
    style_button(&mut accept, true);
    row.fixed(&accept, 112);
    let result = Rc::new(RefCell::new(None));
    let answer = result.clone();
    let mut accept_window = window.clone();
    let mut save_message = message_buffer.clone();
    accept.set_callback(move |_| {
        let candidate = read_config(&dll);
        match candidate.validate() {
            Ok(()) => {
                *answer.borrow_mut() = Some(candidate);
                accept_window.hide();
            }
            Err(e) => save_message.set_text(&e),
        }
    });
    row.end();
    column.fixed(&row, 42);
    column.end();
    window.end();
    apply_font(&mut column.as_group().unwrap(), size);
    window.resizable(&column);
    window.size_range(780, 460, 0, 0);
    window.make_modal(true);
    window.set_callback(|w| w.hide());
    window.show();
    platform::set_window_dark(window.raw_handle() as _, DARK.get().unwrap_or(false));
    while window.shown() {
        app::wait_for(0.05).ok();
        refresh_system_appearance();
        let response = pending.borrow().as_ref().map(mpsc::Receiver::try_recv);
        let result = match response {
            Some(Ok(result)) => Some(result),
            Some(Err(mpsc::TryRecvError::Disconnected)) => Some(Err("后台控制线程不可用。".into())),
            _ => None,
        };
        if let Some(result) = result {
            message_buffer.set_text(&result.unwrap_or_else(|e| format!("连接失败\n{e}")));
            pending.borrow_mut().take();
            test.activate();
        }
        handle_native(&mut window, native, parent);
    }
    let answer = result.borrow_mut().take();
    Window::delete(window);
    answer
}

struct DialogView {
    window: Window,
    result: Rc<Cell<Option<usize>>>,
}
impl DialogView {
    fn new(title: &str, body: &str, details: Option<&str>, buttons: &[&str]) -> Self {
        let size = UI_TEXT_SIZE.get();
        let (_, _, screen_w, screen_h) = app::screen_work_area(0);
        let width = (if details.is_some() { 860 } else { 580 }).min(screen_w - 48);
        let height = (if details.is_some() {
            520 + size * 4
        } else {
            240 + size * 3
        })
        .min(screen_h - 72);
        let mut window = Window::default()
            .with_size(width, height)
            .with_label(title)
            .center_screen();
        window.set_color(PAPER);
        let mut column = Flex::default_fill().column();
        column.set_margin(24);
        column.set_pad(16);
        let mut heading = label(title);
        heading.set_label_font(Font::HelveticaBold);
        heading.set_label_size(size + 5);
        column.fixed(&heading, size + 16);
        if let Some(details) = details {
            let mut intro = label(body);
            intro.set_label_size(size);
            intro.set_align(Align::Left | Align::Inside | Align::Wrap);
            column.fixed(&intro, size * 4 + 8);
            let mut caption = section("运行与连接信息");
            caption.set_label_size(size);
            column.fixed(&caption, size + 6);
            let (mut info, _) = dialog_text(details);
            info.wrap_mode(WrapMode::None, 0);
            info.set_text_size(size.min(15));
            info.set_frame(FrameType::DownBox);
            info.set_color(SURFACE);
            info.set_text_color(MUTED);
        } else {
            dialog_text(body);
        }
        let mut row = Flex::default().row();
        row.set_pad(12);
        if let Some(details) = details {
            let mut copy = Button::default().with_label("复制信息");
            style_button(&mut copy, false);
            copy.set_label_size(size);
            row.fixed(&copy, (size * 6).max(112));
            let text = format!("{title}\n{body}\n\n{details}");
            copy.set_callback(move |b| {
                app::copy(&text);
                b.set_label("已复制");
            });
        }
        Frame::default();
        let result = Rc::new(Cell::new(None));
        for (i, text) in buttons.iter().enumerate() {
            // Plain Button deliberately avoids ReturnButton's decorative return-arrow glyph.
            let mut button = Button::default().with_label(text);
            style_button(&mut button, i == 1 || buttons.len() == 1);
            button.set_label_size(size);
            row.fixed(&button, (text.chars().count() as i32 * size + 32).max(104));
            if buttons.len() == 1 {
                button.set_shortcut(Shortcut::None | Key::Enter);
            }
            let answer = result.clone();
            let mut w = window.clone();
            button.set_callback(move |_| {
                answer.set(Some(i));
                w.hide();
            });
        }
        row.end();
        column.fixed(&row, 40);
        column.end();
        window.end();
        window.resizable(&column);
        let minimum = if details.is_some() { 420 } else { 300 };
        window.size_range(width.min(480), height.min(minimum), 0, 0);
        window.make_modal(true);
        window.set_callback(|w| w.hide());
        Self { window, result }
    }
    fn show(&mut self) {
        self.window.show();
        platform::set_window_dark(self.window.raw_handle() as _, DARK.get().unwrap_or(false));
    }
    fn run(
        mut self,
        native: &mpsc::Receiver<NativeEvent>,
        parent: app::Sender<Action>,
    ) -> Option<usize> {
        self.show();
        while self.window.shown() {
            app::wait_for(0.05).ok();
            refresh_system_appearance();
            handle_native(&mut self.window, native, parent);
        }
        let answer = self.result.get();
        Window::delete(self.window);
        answer
    }
}
pub(super) fn alert(native: &mpsc::Receiver<NativeEvent>, parent: app::Sender<Action>, body: &str) {
    DialogView::new("操作未完成", body, None, &["关闭"]).run(native, parent);
}
pub(super) fn connection_failed(
    error: &str,
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
) -> bool {
    DialogView::new(
        "DLL 连接失败",
        "打开 DLL 连接设置，选择本机 Control Center 或 FnKey 提供的 InsydeDCHU.dll，并测试连接。",
        Some(error),
        &["稍后", "配置 DLL"],
    )
    .run(native, parent)
        == Some(1)
}
pub(super) fn confirm(
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
    body: &str,
    buttons: &[&str],
) -> Option<usize> {
    DialogView::new("确认操作", body, None, buttons).run(native, parent)
}
pub(super) fn about(
    snapshot: Option<&Snapshot>,
    settings: &Settings,
    path: &std::path::Path,
    native: &mpsc::Receiver<NativeEvent>,
    parent: app::Sender<Action>,
) {
    about::view(snapshot, settings, path).run(native, parent);
}
// Used only by the explicitly requested --smoke UI check; never opens a real hardware connection.
pub(super) fn capture_preview(
    snapshot: Option<&Snapshot>,
    settings: &Settings,
    path: &std::path::Path,
) {
    let mut view = about::view(snapshot, settings, path);
    view.show();
    app::check();
    capture(&mut view.window, "clevo-fltk-about.ppm");
    view.window.hide();
    Window::delete(view.window);
}

#[cfg(test)]
pub(super) fn verify_dialog_contract() {
    fn find_button(group: &Group, label: &str) -> Option<fltk::widget::Widget> {
        for i in 0..group.children() {
            let w = group.child(i).unwrap();
            if w.label() == label {
                return Some(w);
            }
            if let Some(g) = w.as_group()
                && let Some(w) = find_button(&g, label)
            {
                return Some(w);
            }
        }
        None
    }
    UI_TEXT_SIZE.set(21);
    let dialog = DialogView::new(
        "确认操作",
        "有未保存修改。",
        None,
        &["取消", "保存后退出", "不保存退出"],
    );
    let mut button = find_button(&dialog.window.as_group().unwrap(), "保存后退出").unwrap();
    assert!(button.x() >= 0 && button.x() + button.w() <= dialog.window.w());
    assert!(button.w() >= 5 * 21);
    button.do_callback();
    assert_eq!(dialog.result.get(), Some(1));
    Window::delete(dialog.window);
    let mut dialog = DialogView::new("操作未完成", "测试消息", None, &["关闭"]);
    dialog.window.do_callback();
    assert_eq!(dialog.result.get(), None);
    Window::delete(dialog.window);
    let dialog = about::view(
        None,
        &Settings::default(),
        std::path::Path::new("config.json"),
    );
    let group = dialog.window.as_group().unwrap();
    assert!(find_button(&group, "复制全部信息").is_some());
    for (tab, content) in [
        ("项目与开发者", "GitHub 仓库  ↗"),
        ("环境信息", "系统构建"),
        ("使用提示", "单节点曲线"),
        ("运行概览", "风扇快照"),
    ] {
        find_button(&group, tab).unwrap().do_callback();
        let item = find_button(&group, content).unwrap();
        if tab == "项目与开发者" {
            assert_eq!(
                item.tooltip().as_deref(),
                Some("https://github.com/XiaoQing235/ClevoFanControl")
            );
        }
        let mut parent = item.parent().unwrap();
        while parent.as_widget_ptr() != group.as_widget_ptr() {
            assert!(parent.visible());
            parent = parent.parent().unwrap();
        }
    }
    let close = find_button(&group, "关闭").unwrap();
    assert!(close.y() + close.h() <= dialog.window.h());
    assert!(close.x() + close.w() <= dialog.window.w());
    Window::delete(dialog.window);
    UI_TEXT_SIZE.set(13);
}
