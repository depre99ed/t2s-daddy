//! The mouse in the F10 menu. While the menu is open the pointer is shown, the window's mouse
//! messages are the menu's (the title is given none), and this file says what each one does:
//! where the pointer is (the panel's own measures, `larp_gpu::overlay::t2::menu::pointed`, so that
//! what is lit and what is clicked is what is drawn, wherever the design puts it), what a click
//! comes to, and what the wheel does.
//!
//! - A tab clicked is opened; the pointer over a tab or a row lights it.
//! - A row clicked: its value after (left button) or before (right button) the one it has, a
//!   switch flips, a button does what Enter does on it ([`super::look::press_act`]).
//! - The wheel scrolls the list (or walks the values being chosen from).
//! - While values are being chosen from, a click on one takes it; any other click cancels. A
//!   question over the panel (reset the tab?) is answered by its two buttons.
//!
//! The decisions ([`click`], [`hover`], [`wheel`]) are pure, and tested; [`message`] reads the
//! window's message and hands it to the menu's state.

use larp_gpu::overlay::t2::menu::Hit;

/// A mouse button the menu acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Left,
    Right,
}

/// What the menu is doing, as far as the mouse is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// The tabs and rows.
    Browsing,
    /// The values of a row being chosen from.
    Choosing,
    /// A question over the panel.
    Asking,
    /// Waiting for a key, a colour's code or the import's file dialog: the mouse leaves it be.
    Busy,
}

/// One thing a click does, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    OpenTab(usize),
    /// The cursor goes to the row (the place among the tab's rows).
    PickRow(usize),
    /// The picked row's value goes on (left button) or back (right button).
    Press(Button),
    /// The picked row's value `k` of a segmented control is taken (left button); the right
    /// button steps back as [`Step::Press`] does.
    Segment(usize, Button),
    /// The value is taken.
    ChooseOption(usize),
    /// A press of the menu's own (`menu::CONFIRM`, `menu::BACK`, `menu::UP`...).
    Act(u32),
    /// The search's field takes the cursor (the search opens if it was not).
    Search,
    /// One of the search's quick filters is looked for.
    Chip(usize),
}

/// The pointer's state in the menu.
#[derive(Default)]
pub(super) struct Pointer {
    /// What the pointer lights.
    pub(super) hover: Option<Hit>,
    /// Where it was last, as a fraction of the window's width and height.
    pub(super) at: Option<(f32, f32)>,
}

/// What a click on `hit` with `button` does.
pub(super) fn click(mode: Mode, hit: Option<Hit>, button: Button) -> Vec<Step> {
    use super::menu::{BACK, CONFIRM};
    let Some(hit) = hit else { return Vec::new() };
    match mode {
        Mode::Busy => Vec::new(),
        Mode::Asking => match (hit, button) {
            (Hit::Yes, Button::Left) => vec![Step::Act(CONFIRM)],
            (Hit::No, Button::Left) | (_, Button::Right) => vec![Step::Act(BACK)],
            _ => Vec::new(),
        },
        Mode::Choosing => match (hit, button) {
            (Hit::Option(n), Button::Left) => vec![Step::ChooseOption(n)],
            (Hit::Tab(n), Button::Left) => vec![Step::Act(BACK), Step::OpenTab(n)],
            _ => vec![Step::Act(BACK)],
        },
        Mode::Browsing => match hit {
            Hit::Tab(n) => vec![Step::OpenTab(n)],
            Hit::Row(n) => vec![Step::PickRow(n), Step::Press(button)],
            Hit::Segment(n, k) => vec![Step::PickRow(n), Step::Segment(k, button)],
            Hit::Search if button == Button::Left => vec![Step::Search],
            Hit::Chip(k) if button == Button::Left => vec![Step::Chip(k)],
            _ => Vec::new(),
        },
    }
}

/// What the pointer over `hit` lights.
pub(super) fn hover(mode: Mode, hit: Option<Hit>) -> Option<Hit> {
    match (mode, hit?) {
        (Mode::Browsing, h @ (Hit::Tab(_) | Hit::Row(_) | Hit::Search | Hit::Chip(_))) => Some(h),
        // A value of a segmented control lights its row.
        (Mode::Browsing, Hit::Segment(n, _)) => Some(Hit::Row(n)),
        (Mode::Choosing, h @ (Hit::Option(_) | Hit::Tab(_))) => Some(h),
        _ => None,
    }
}

/// How far one notch of the wheel scrolls the list, in pixels of a 1080-line output.
pub(super) const WHEEL_STEP: f32 = 60.0;

/// What the wheel does: `notches` turned (up is positive).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Wheel {
    Nothing,
    /// The values being chosen from: the cursor goes up or down (these presses of the menu's).
    Act(u32),
    /// The list's scroll goes to this (from the scroll it has, `scroll`, inside 0 to `max`).
    Scroll(f32),
}

pub(super) fn wheel(mode: Mode, notches: f32, scroll: f32, max: f32) -> Wheel {
    use super::menu::{DOWN, UP};
    if notches == 0.0 {
        return Wheel::Nothing;
    }
    match mode {
        Mode::Choosing => Wheel::Act(if notches > 0.0 { UP } else { DOWN }),
        Mode::Browsing => {
            let to = (scroll - notches * WHEEL_STEP).clamp(0.0, max.max(0.0));
            if (to - scroll).abs() < 0.01 { Wheel::Nothing } else { Wheel::Scroll(to) }
        }
        Mode::Asking | Mode::Busy => Wheel::Nothing,
    }
}

/// A window message of the mouse, read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Event {
    /// The pointer moved to this place (a fraction of the window's width and height).
    Moved(f32, f32),
    Pressed(Button, f32, f32),
    /// The wheel turned by this many notches (up is positive) with the pointer there.
    Wheeled(f32, f32, f32),
}

/// A place in the window's client area as a fraction of its size.
fn fraction(x: i32, y: i32, width: i32, height: i32) -> Option<(f32, f32)> {
    (width > 0 && height > 0).then(|| ((x as f32 / width as f32).clamp(0.0, 1.0), (y as f32 / height as f32).clamp(0.0, 1.0)))
}

/// The window's mouse message read as an event; none for one the menu does not act on (a button
/// let go, the middle button, the wheel sideways). The place of a wheel message is in screen
/// coordinates (`client` turns it into the window's).
#[cfg(windows)]
fn read(hwnd: windows_sys::Win32::Foundation::HWND, message: u32, wparam: usize, lparam: isize) -> Option<Event> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
    let size = || -> Option<(i32, i32)> {
        let mut rect = RECT::default();
        // SAFETY: a plain query on a live window.
        (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0).then_some((rect.right - rect.left, rect.bottom - rect.top))
    };
    match message {
        wm::WM_MOUSEMOVE => {
            let (w, h) = size()?;
            let (a, d) = fraction(x, y, w, h)?;
            Some(Event::Moved(a, d))
        }
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK | wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => {
            let (w, h) = size()?;
            let (a, d) = fraction(x, y, w, h)?;
            let button = if matches!(message, wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK) { Button::Left } else { Button::Right };
            Some(Event::Pressed(button, a, d))
        }
        wm::WM_MOUSEWHEEL => {
            let notches = f32::from(((wparam >> 16) as u16) as i16) / 120.0;
            let mut at = POINT { x, y };
            // SAFETY: a plain conversion on a live window.
            if unsafe { ScreenToClient(hwnd, &mut at) } == 0 {
                return None;
            }
            let (w, h) = size()?;
            let (a, d) = fraction(at.x, at.y, w, h)?;
            Some(Event::Wheeled(notches, a, d))
        }
        _ => None,
    }
}

/// A message of the window while the menu is open: whether it is the menu's (the title gets
/// nothing of the mouse meanwhile). The pointer is the arrow over the window's picture.
#[cfg(windows)]
pub fn message(hwnd: windows_sys::Win32::Foundation::HWND, message: u32, wparam: usize, lparam: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if message == wm::WM_SETCURSOR {
        if (lparam as u16) != wm::HTCLIENT as u16 {
            return false;
        }
        // SAFETY: the system's arrow, which is never freed.
        unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
        return true;
    }
    // Every message of the mouse in the window's picture, from the move to the sideways wheel.
    if !(wm::WM_MOUSEMOVE..=wm::WM_MOUSEHWHEEL).contains(&message) {
        return false;
    }
    if let Some(event) = read(hwnd, message, wparam, lparam) {
        super::menu::pointer_event(event);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::menu::{BACK, CONFIRM, DOWN, UP};
    use super::*;

    #[test]
    fn a_tab_opens_and_a_row_goes_on_with_the_left_button_and_back_with_the_right() {
        assert_eq!(click(Mode::Browsing, Some(Hit::Tab(4)), Button::Left), [Step::OpenTab(4)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Tab(4)), Button::Right), [Step::OpenTab(4)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Row(2)), Button::Left), [Step::PickRow(2), Step::Press(Button::Left)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Row(2)), Button::Right), [Step::PickRow(2), Step::Press(Button::Right)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Segment(2, 1)), Button::Left), [Step::PickRow(2), Step::Segment(1, Button::Left)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Search), Button::Left), [Step::Search]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Chip(3)), Button::Left), [Step::Chip(3)]);
        assert_eq!(click(Mode::Browsing, Some(Hit::Search), Button::Right), [], "the right button leaves the search be");
        assert_eq!(click(Mode::Asking, Some(Hit::Search), Button::Left), [], "a question over the panel comes first");
        assert_eq!(hover(Mode::Browsing, Some(Hit::Chip(1))), Some(Hit::Chip(1)));
        assert_eq!(hover(Mode::Browsing, Some(Hit::Segment(2, 1))), Some(Hit::Row(2)));
        for hit in [Some(Hit::Panel), Some(Hit::Yes), Some(Hit::Option(1)), None] {
            assert!(click(Mode::Browsing, hit, Button::Left).is_empty(), "{hit:?}");
        }
    }

    #[test]
    fn while_choosing_a_value_a_click_takes_it_and_any_other_cancels() {
        assert_eq!(click(Mode::Choosing, Some(Hit::Option(3)), Button::Left), [Step::ChooseOption(3)]);
        assert_eq!(click(Mode::Choosing, Some(Hit::Option(3)), Button::Right), [Step::Act(BACK)]);
        assert_eq!(click(Mode::Choosing, Some(Hit::Row(1)), Button::Left), [Step::Act(BACK)]);
        assert_eq!(click(Mode::Choosing, Some(Hit::Panel), Button::Left), [Step::Act(BACK)]);
        assert_eq!(click(Mode::Choosing, Some(Hit::Tab(2)), Button::Left), [Step::Act(BACK), Step::OpenTab(2)]);
        assert!(click(Mode::Choosing, None, Button::Left).is_empty(), "outside the panel nothing happens");
    }

    #[test]
    fn a_question_is_answered_by_its_buttons_only() {
        assert_eq!(click(Mode::Asking, Some(Hit::Yes), Button::Left), [Step::Act(CONFIRM)]);
        assert_eq!(click(Mode::Asking, Some(Hit::No), Button::Left), [Step::Act(BACK)]);
        assert_eq!(click(Mode::Asking, Some(Hit::Yes), Button::Right), [Step::Act(BACK)], "the right button says no");
        assert!(click(Mode::Asking, Some(Hit::Row(0)), Button::Left).is_empty());
        assert!(click(Mode::Asking, Some(Hit::Tab(0)), Button::Left).is_empty());
    }

    #[test]
    fn nothing_is_clicked_while_a_key_or_a_dialog_is_waited_for() {
        for hit in [Hit::Tab(0), Hit::Row(0), Hit::Option(0), Hit::Yes, Hit::No, Hit::Panel] {
            assert!(click(Mode::Busy, Some(hit), Button::Left).is_empty());
            assert!(click(Mode::Busy, Some(hit), Button::Right).is_empty());
            assert_eq!(hover(Mode::Busy, Some(hit)), None);
        }
    }

    #[test]
    fn the_pointer_lights_what_it_could_act_on() {
        assert_eq!(hover(Mode::Browsing, Some(Hit::Row(3))), Some(Hit::Row(3)));
        assert_eq!(hover(Mode::Browsing, Some(Hit::Tab(1))), Some(Hit::Tab(1)));
        assert_eq!(hover(Mode::Browsing, Some(Hit::Panel)), None);
        assert_eq!(hover(Mode::Browsing, None), None);
        assert_eq!(hover(Mode::Choosing, Some(Hit::Option(2))), Some(Hit::Option(2)));
        assert_eq!(hover(Mode::Choosing, Some(Hit::Row(2))), None, "the rows are not what a click does then");
        assert_eq!(hover(Mode::Asking, Some(Hit::Yes)), None);
    }

    #[test]
    fn the_wheel_scrolls_inside_the_list_and_walks_the_values() {
        // Up is toward the top: the scroll falls, by 60 a notch, never below 0 or past the end.
        assert_eq!(wheel(Mode::Browsing, 1.0, 200.0, 500.0), Wheel::Scroll(140.0));
        assert_eq!(wheel(Mode::Browsing, -2.0, 200.0, 500.0), Wheel::Scroll(320.0));
        assert_eq!(wheel(Mode::Browsing, 5.0, 100.0, 500.0), Wheel::Scroll(0.0));
        assert_eq!(wheel(Mode::Browsing, -9.0, 100.0, 500.0), Wheel::Scroll(500.0));
        assert_eq!(wheel(Mode::Browsing, 1.0, 0.0, 500.0), Wheel::Nothing, "already at the top");
        assert_eq!(wheel(Mode::Browsing, -1.0, 500.0, 500.0), Wheel::Nothing, "already at the end");
        assert_eq!(wheel(Mode::Browsing, 1.0, 0.0, 0.0), Wheel::Nothing, "a list that fits does not scroll");
        assert_eq!(wheel(Mode::Browsing, 0.0, 10.0, 500.0), Wheel::Nothing);
        assert_eq!(wheel(Mode::Choosing, 1.0, 0.0, 0.0), Wheel::Act(UP));
        assert_eq!(wheel(Mode::Choosing, -1.0, 0.0, 0.0), Wheel::Act(DOWN));
        assert_eq!(wheel(Mode::Asking, 1.0, 10.0, 500.0), Wheel::Nothing);
        assert_eq!(wheel(Mode::Busy, 1.0, 10.0, 500.0), Wheel::Nothing);
    }

    #[test]
    fn the_places_are_fractions_of_the_window_and_stay_inside_it() {
        assert_eq!(fraction(960, 540, 1920, 1080), Some((0.5, 0.5)));
        assert_eq!(fraction(-20, 2000, 1920, 1080), Some((0.0, 1.0)));
        assert_eq!(fraction(10, 10, 0, 1080), None);
    }
}
