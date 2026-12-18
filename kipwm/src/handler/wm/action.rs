use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask, Window};

use super::{
    WM,
    focus::{focus_and_warp, focused_index, is_mapped, switch_workspace, wrap_next, wrap_prev},
    layout::{
        map_intent, move_floating, next_layout, prev_layout, resize_floating, retile, switch_layout,
    },
};
use crate::{
    config::layout::rhai::Rect,
    handler::ewmh,
    wm::{FourDir, focus::{focus_window, with_no_enter_mask}},
};

#[derive(Debug, Clone)]
pub enum WMAction {
    TagSwitch(usize),
    TagWindowSwitch(usize),
    Kill,
    FocusNext,
    FocusPrevious,
    SwapNext,
    SwapPrevious,
    SwitchLayout(String),
    NextLayout,
    PrevLayout,
    MaxOn,
    MaxOff,
    FloatingOn,
    FloatingOff,
    Move(FourDir, u16),
    Resize(FourDir, i16),
    Nop,
}

impl WMAction {
    pub fn execute(&self, wm: &mut WM) {
        match self {
            WMAction::Kill => {
                if let Some(win) = wm.state.focused()
                    && wm.state.windows().contains(&win)
                {
                    if ewmh::atom_in_property(
                        wm.conn,
                        win,
                        wm.atoms.wm_protocols,
                        wm.atoms.wm_delete_window,
                    ) {
                        let data = [wm.atoms.wm_delete_window, 0, 0, 0, 0];
                        wm.conn
                            .send_event(
                                false,
                                win,
                                EventMask::NO_EVENT,
                                ClientMessageEvent::new(32, win, wm.atoms.wm_protocols, data),
                            )
                            .unwrap();
                    } else {
                        wm.conn.kill_client(win).unwrap();
                    }
                }
            }
            WMAction::FocusNext => {
                with_no_enter_mask(wm, |wm| {
                    if focused_index(wm).is_some() {
                        let windows: Vec<Window> = wm
                            .state
                            .windows()
                            .iter()
                            .copied()
                            .filter(|&w| is_mapped(wm, w))
                            .collect();
                        if let Some(cur) = focused_index(wm).or(Some(0usize)) {
                            let next = windows[wrap_next(cur, windows.len())];
                            focus_and_warp(wm, next);
                        }
                    }
                });
            }
            WMAction::FocusPrevious => {
                with_no_enter_mask(wm, |wm| {
                    if focused_index(wm).is_some() {
                        let windows: Vec<Window> = wm
                            .state
                            .windows()
                            .iter()
                            .copied()
                            .filter(|&w| is_mapped(wm, w))
                            .collect();
                        if let Some(cur) = focused_index(wm).or_else(|| Some(windows.len() - 1)) {
                            let prev = windows[wrap_prev(cur, windows.len())];
                            focus_and_warp(wm, prev);
                        }
                    }
                });
            }
            WMAction::SwapNext => {
                if let Some(win) = wm.state.focused() {
                    let mapped: Vec<Window> = wm
                        .state
                        .windows()
                        .iter()
                        .copied()
                        .filter(|&w| is_mapped(wm, w))
                        .collect();

                    if let Some(cur) = mapped.iter().position(|&w| w == win) {
                        let next = mapped[wrap_next(cur, mapped.len())];
                        let i = wm.state.windows().iter().position(|&w| w == win).unwrap();
                        let j = wm.state.windows().iter().position(|&w| w == next).unwrap();
                        wm.state.windows_mut().swap(i, j);

                        let intent = retile(wm);

                        for w in intent.unmapped.iter() {
                            wm.ignore_unmaps.insert(*w);
                        }

                        map_intent(wm, intent);

                        if is_mapped(wm, win) {
                            focus_and_warp(wm, win);
                        }
                    }
                }
            }
            WMAction::SwapPrevious => {
                if let Some(win) = wm.state.focused() {
                    let mapped: Vec<Window> = wm
                        .state
                        .windows()
                        .iter()
                        .copied()
                        .filter(|&w| is_mapped(wm, w))
                        .collect();
                    if let Some(cur) = mapped.iter().position(|&w| w == win) {
                        let next = mapped[wrap_prev(cur, mapped.len())];
                        let i = wm.state.windows().iter().position(|&w| w == win).unwrap();
                        let j = wm.state.windows().iter().position(|&w| w == next).unwrap();
                        wm.state.windows_mut().swap(i, j);

                        let intent = retile(wm);

                        for w in intent.unmapped.iter() {
                            wm.ignore_unmaps.insert(*w);
                        }

                        map_intent(wm, intent);

                        if is_mapped(wm, win) {
                            focus_and_warp(wm, win);
                        }
                    }
                }
            }
            WMAction::TagSwitch(idx) => {
                if *idx == wm.state.active_tag {
                    return;
                }

                with_no_enter_mask(wm, |wm| {
                    switch_workspace(wm, *idx);

                    if wm.state.focused().is_none() {
                        if let Some(w) = wm.state.windows().last().copied() {
                            focus_and_warp(wm, w);
                        } else {
                            focus_window(wm, None);
                        }
                    }
                });
            }
            WMAction::TagWindowSwitch(idx) => {
                if *idx == wm.state.active_tag {
                    return;
                }

                if let Some(win) = wm.state.focused()
                    && wm.state.windows().contains(&win)
                {
                    dbg!("TAG:", win);

                    wm.ignore_unmaps.insert(win);
                    wm.state.remove_window_in_tag(win);
                    focus_window(wm, wm.state.windows().last().copied());
                    wm.conn
                        .clear_area(false, wm.screen.root, 0, 0, 0, 0)
                        .unwrap();

                    wm.state.window_to_tag(win, *idx);

                    with_no_enter_mask(wm, |wm| {
                        switch_workspace(wm, *idx);

                        if wm.state.windows().contains(&win) {
                            focus_and_warp(wm, win);
                        } else if let Some(w) = wm.state.windows().last().copied() {
                            focus_and_warp(wm, w);
                        }
                    });
                }
            }
            WMAction::SwitchLayout(name) => {
                eprintln!("SWITCH_LAYOUT HIT: {name}");
                eprintln!("active_layout before = {}", wm.state.active_layout);
                switch_layout(wm, name);
                eprintln!("active_layout now = {}", wm.state.active_layout);
            }
            WMAction::NextLayout => {
                next_layout(wm);
            }
            WMAction::PrevLayout => {
                prev_layout(wm);
            }
            WMAction::MaxOn => todo!(),
            WMAction::MaxOff => todo!(),
            WMAction::FloatingOn => {
                if let Some(win) = wm.state.focused()
                    && !wm.state.floating_windows.contains_key(&win)
                {
                    wm.state.floating_windows.insert(
                        win,
                        wm.state
                            .floating_rects_saved
                            .get(&win)
                            .copied()
                            .unwrap_or(Rect::default_float(wm)),
                    );

                    let intent = retile(wm);
                    map_intent(wm, intent);
                }
            }
            WMAction::FloatingOff => {
                if let Some(win) = wm.state.focused() {
                    if let Some(rect) = wm.state.floating_windows.remove(&win) {
                        wm.state.floating_rects_saved.insert(win, rect);
                    }

                    let intent = retile(wm);
                    map_intent(wm, intent);
                }
            }
            WMAction::Move(dir, delta) => {
                with_no_enter_mask(wm, |wm| {
                    if let Some(win) = wm.state.focused() {
                        move_floating(wm, win, *dir, *delta)
                    }
                });
            }
            WMAction::Resize(dir, delta) => {
                with_no_enter_mask(wm, |wm| {
                    if let Some(win) = wm.state.focused() {
                        resize_floating(wm, win, *dir, *delta)
                    }
                });
            }
            WMAction::Nop => (),
        }
    }
}
