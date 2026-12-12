use super::*;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const HEIGHT: i32 = 44;
const BUTTON: i32 = 46;
const TOOLS: i32 = 5 * BUTTON;
const CLOSE_HOVER: Color = Color::from_rgb(196, 43, 28);

// Both forms of WM_NCCALCSIZE start with the proposed window rectangle.
// Keep the native frame on three sides and reclaim only the caption.
unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    unsafe {
        if msg == WM_NCCALCSIZE {
            let rect = l as *mut RECT;
            let outer = *rect;
            DefSubclassProc(hwnd, msg, w, l);
            let inset = if IsZoomed(hwnd) != 0 {
                (*rect).left - outer.left
            } else {
                0
            };
            (*rect).top = outer.top + inset;
            return 0;
        }
        if msg == WM_NCHITTEST {
            let mut pt = POINT {
                x: l as i16 as i32,
                y: (l >> 16) as i16 as i32,
            };
            let mut rc = RECT::default();
            ScreenToClient(hwnd, &mut pt);
            GetClientRect(hwnd, &mut rc);
            if (0..rc.right).contains(&pt.x) && (0..rc.bottom).contains(&pt.y) {
                let dpi = GetDpiForWindow(hwnd) as i32;
                let px = |n| (n * dpi + 48) / 96;
                return if IsZoomed(hwnd) == 0 && pt.y < px(5) {
                    if pt.x < px(8) {
                        HTTOPLEFT
                    } else if pt.x >= rc.right - px(8) {
                        HTTOPRIGHT
                    } else {
                        HTTOP
                    }
                } else if pt.y < px(HEIGHT) && pt.x < rc.right - px(TOOLS) {
                    HTCAPTION
                } else {
                    HTCLIENT
                } as isize;
            }
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub(super) fn show(win: &mut Window) {
    // FLTK destroys the HWND when the user hides the window to the tray.
    let new_handle = !win.shown();
    win.show();
    if !new_handle {
        return;
    }
    let hwnd = win.raw_handle() as HWND;
    platform::set_window_dark(hwnd as _, DARK.get().unwrap_or(false));
    unsafe {
        if SetWindowSubclass(hwnd, Some(frame_proc), 1, 0) != 0 {
            // Keep the saved client origin and height stable across launches.
            let mut origin = POINT::default();
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                bounds.left,
                origin.y,
                bounds.right - bounds.left,
                bounds.bottom - origin.y,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub(super) fn build(
    root: &mut Flex,
    init_mode: &str,
    mode_dot: Rc<Cell<Color>>,
    tx: app::Sender<Action>,
) -> (Frame, Frame) {
    let mut bar = Flex::default().row();
    bar.set_frame(FrameType::FlatBox);
    bar.set_color(SURFACE);
    bar.set_pad(0);
    let mut icon = Frame::default();
    if let Ok(mut image) = fltk::image::PngImage::from_data(include_bytes!("../../assets/Fan.png"))
    {
        image.scale(23, 23, true, true);
        icon.set_image(Some(image));
    }
    bar.fixed(&icon, 48);
    let mut brand = section("ClevoFanControl");
    brand.set_label_color(INK);
    bar.fixed(&brand, 166);
    let mode = status_tag(init_mode, Some(mode_dot), INK);
    bar.fixed(&mode, 190);
    let mut running = label("运行：—");
    running.set_label_color(MUTED);
    running.set_align(Align::Left | Align::Inside | Align::Clip);
    let glyphs = Font::Symbol;
    Font::set_font(glyphs, " Segoe MDL2 Assets");
    for (glyph, tip, action) in [
        ("\u{e946}", "关于", Action::About),
        ("\u{e713}", "设置", Action::Settings),
        ("\u{e921}", "最小化", Action::Minimize),
        ("\u{e922}", "最大化 / 还原", Action::Maximize),
        ("\u{e8bb}", "关闭", Action::Close),
    ] {
        let mut b = Button::default();
        b.set_frame(FrameType::NoBox);
        b.set_tooltip(tip);
        let hover = track_hover(&mut b, true);
        b.draw(move |b| {
            let close = matches!(action, Action::Close) && hover.get();
            let bg = if close {
                CLOSE_HOVER
            } else if hover.get() {
                BORDER
            } else {
                SURFACE
            };
            draw::draw_rect_fill(b.x(), b.y(), b.w(), b.h(), bg);
            let glyph = if matches!(action, Action::Maximize)
                && unsafe { IsZoomed(b.window().unwrap().raw_handle() as HWND) != 0 }
            {
                "\u{e923}"
            } else {
                glyph
            };
            let tool = matches!(action, Action::Settings | Action::About);
            draw::set_font(glyphs, if tool { 16 } else { 11 });
            draw::set_draw_color(if close {
                Color::White
            } else if tool {
                MUTED
            } else {
                INK
            });
            draw::draw_text2(
                glyph,
                b.x(),
                b.y(),
                b.w(),
                b.h(),
                Align::Center | Align::Inside,
            );
            if b.has_focus() {
                draw_focus_ring(b.x(), b.y(), b.w(), b.h());
            }
        });
        b.set_callback(move |_| tx.send(action));
        bar.fixed(&b, BUTTON);
    }
    bar.end();
    root.fixed(&bar, HEIGHT);
    (mode, running)
}
