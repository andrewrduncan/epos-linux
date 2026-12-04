//! Controller navigation (Gaming Mode hands the app Steam's virtual Xbox pad).
//! D-pad / left stick move and adjust (with key-repeat), A accept, B back,
//! LB/RB switch tabs, Y reset.

use gilrs::{Axis, Button, EventType, Gilrs};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Accept,
    Back,
    PrevTab,
    NextTab,
    Reset,
}

const FIRST_REPEAT: Duration = Duration::from_millis(350);
const REPEAT: Duration = Duration::from_millis(70);

pub struct Pad {
    gilrs: Option<Gilrs>,
    held: Option<(Nav, Instant, Instant)>,
    stick: Option<Nav>,
    stick_pad: Option<gilrs::GamepadId>,
}

impl Pad {
    pub fn new() -> Self {
        Self { gilrs: Gilrs::new().ok(), held: None, stick: None, stick_pad: None }
    }

    pub fn connected(&self) -> bool {
        self.gilrs.as_ref().is_some_and(|g| g.gamepads().next().is_some())
    }

    pub fn poll(&mut self) -> Vec<Nav> {
        let mut out = Vec::new();
        let Some(g) = self.gilrs.as_mut() else { return out };
        let now = Instant::now();
        while let Some(ev) = g.next_event() {
            match ev.event {
                EventType::ButtonPressed(b, _) => {
                    let nav = match b {
                        Button::DPadLeft => Some(Nav::Left),
                        Button::DPadRight => Some(Nav::Right),
                        Button::DPadUp => Some(Nav::Up),
                        Button::DPadDown => Some(Nav::Down),
                        Button::South => Some(Nav::Accept),
                        Button::East => Some(Nav::Back),
                        Button::North => Some(Nav::Reset),
                        Button::LeftTrigger => Some(Nav::PrevTab),
                        Button::RightTrigger => Some(Nav::NextTab),
                        _ => None,
                    };
                    if let Some(n) = nav {
                        out.push(n);
                        if matches!(n, Nav::Left | Nav::Right | Nav::Up | Nav::Down) {
                            self.held = Some((n, now, now));
                        }
                    }
                }
                EventType::ButtonReleased(b, _) => {
                    if matches!(b, Button::DPadLeft | Button::DPadRight | Button::DPadUp | Button::DPadDown) {
                        self.held = None;
                    }
                }
                EventType::AxisChanged(axis, v, _) => {
                    let dir = match axis {
                        Axis::LeftStickX if v > 0.6 => Some(Some(Nav::Right)),
                        Axis::LeftStickX if v < -0.6 => Some(Some(Nav::Left)),
                        Axis::LeftStickY if v > 0.6 => Some(Some(Nav::Up)),
                        Axis::LeftStickY if v < -0.6 => Some(Some(Nav::Down)),
                        Axis::LeftStickX | Axis::LeftStickY if v.abs() < 0.3 => Some(None),
                        _ => None,
                    };
                    if let Some(d) = dir
                        && d != self.stick
                    {
                        self.stick = d;
                        self.stick_pad = Some(ev.id);
                        match d {
                            Some(n) => {
                                out.push(n);
                                self.held = Some((n, now, now));
                            }
                            None => self.held = None,
                        }
                    }
                }
                _ => {}
            }
        }
        // Gamepad events can be dropped; if the repeat came from the stick, confirm it's still pushed.
        if self.stick.is_some()
            && let Some(id) = self.stick_pad
        {
            let pad = g.gamepad(id);
            let (x, y) = (pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY));
            if x.abs() < 0.3 && y.abs() < 0.3 {
                self.stick = None;
                self.held = None;
            }
        }
        if let Some((n, start, last)) = self.held
            && now - start > FIRST_REPEAT
            && now - last > REPEAT
        {
            out.push(n);
            self.held = Some((n, start, now));
        }
        out
    }
}
