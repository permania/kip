use rhai::{Dynamic, Scope};
use x11rb::{
    connection::Connection,
    properties::WmSizeHints,
    protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt, PropMode, Window},
    wrapper::ConnectionExt as _,
};

use super::{
    FourDir, StrutPartial, WM,
    focus::{border_colors_for, is_mapped, set_border_colors, wrap_next, wrap_prev},
};
use crate::{
    config::{
        ksn_reader::WMConfig,
        layout::rhai::{LayoutIntent, Rect, WMSlot},
    },
    wm::focus::warp_to_window,
};

pub fn retile(wm: &mut WM) -> LayoutIntent {
    let all_windows = wm.state.windows().to_vec();
    let fullscreen = wm.state.fullscreen_windows_tag();
    let floating = wm.state.floating_windows_tag();

    let windows: Vec<Window> = all_windows
        .iter()
        .filter(|w| !fullscreen.contains(w) && !floating.contains_key(w))
        .copied()
        .collect();

    let n = windows.len();

    if n == 0 {
        return LayoutIntent {
            mapped: vec![],
            unmapped: vec![],
            fullscreen,
            floating,
        };
    }

    let bounds = wm.state.bounds(Rect {
        x: 0,
        y: 0,
        w: wm.screen.width_in_pixels as u32,
        h: wm.screen.height_in_pixels as u32,
    });

    let mut scope = Scope::new();

    let layout = wm
        .layouts
        .get(&wm.state.active_layout)
        .expect("invalid active layout");

    let func_name = &layout.func_name;

    eprintln!("requested layout = {}", wm.state.active_layout);

    let result: Option<WMSlot> = wm
        .state
        .engine
        .call_fn::<Dynamic>(&mut scope, &wm.state.layout_ast, func_name, (n as i64,))
        .ok()
        .and_then(|d| d.try_cast::<WMSlot>());

    let slot: WMSlot = match result {
        Some(s) => s,
        None => WMSlot::Window,
    };

    let rects = slot.compute(n, bounds, wm.config.gap_inner(), wm.config.gap_outer());

    let len = windows.len().min(rects.len());

    let mapped: Vec<(Window, Rect)> = (0..len).map(|i| (windows[i], rects[i])).collect();
    let unmapped = windows[len..].to_vec();

    dbg!(&mapped, &unmapped);

    LayoutIntent {
        mapped,
        unmapped,
        fullscreen,
        floating,
    }
}

fn adjusted_rect(wm: &WM, w: Window, irect: Rect) -> Rect {
    if wm.state.floating_windows().contains_key(&w) {
        let hint_rect = WmSizeHints::get_normal_hints(wm.conn, w)
            .ok()
            .and_then(|r| r.reply().ok())
            .flatten()
            .map(|h| {
                let border = (wm.config.total_border_weight() * 2) as u32;

                let constrain = |value: u32, min: Option<u32>, max: Option<u32>| {
                    let value = min.map_or(value, |min| value.max(min));
                    max.map_or(value, |max| value.min(max))
                };

                Rect {
                    x: irect.x,
                    y: irect.y,

                    w: constrain(
                        irect.w,
                        h.min_size.map(|m| m.0 as u32 + border),
                        h.max_size.map(|m| m.0 as u32 + border),
                    ),

                    h: constrain(
                        irect.h,
                        h.min_size.map(|m| m.1 as u32 + border),
                        h.max_size.map(|m| m.1 as u32 + border),
                    ),
                }
            });

        if let Some(rect) = hint_rect {
            return rect;
        }
    }
    irect
}

pub fn map_intent(wm: &mut WM, intent: LayoutIntent) {
    for (w, rect) in intent.mapped {
        if !is_mapped(wm, w) {
            wm.conn.map_window(w).unwrap();
        }

        configure(wm, w, rect.x, rect.y, rect.w, rect.h);

        let (inner, outer) = border_colors_for(wm, w);

        set_border_colors(
            wm,
            w,
            inner,
            outer,
            wm.config.border_weight_inner(),
            wm.config.border_weight_outer(),
        );
    }

    for w in intent.fullscreen {
        if !is_mapped(wm, w) {
            wm.conn.map_window(w).unwrap();
        }

        configure_borderless(
            wm,
            w,
            0,
            0,
            wm.screen.width_in_pixels as u32,
            wm.screen.height_in_pixels as u32,
        );
    }

    for (w, rect) in intent.floating {
        if !is_mapped(wm, w) {
            wm.conn.map_window(w).unwrap();
        }

        let r = adjusted_rect(wm, w, rect);

        configure(wm, w, r.x, r.y, r.w, r.h);

        let (inner, outer) = border_colors_for(wm, w);

        set_border_colors(
            wm,
            w,
            inner,
            outer,
            wm.config.border_weight_inner(),
            wm.config.border_weight_outer(),
        );
    }

    for w in intent.unmapped {
        if is_mapped(wm, w) {
            wm.conn.unmap_window(w).unwrap();
        }
    }

    wm.conn.flush().unwrap();
}

pub fn set_fullscreen(wm: &mut WM, window: Window, full: bool) {
    dbg!("set_fullscreen called");

    let fs = wm.state.fullscreen_windows_mut();
    if full {
        fs.insert(window);
    } else {
        fs.remove(&window);
    }

    let states: Vec<u32> = if full {
        vec![wm.atoms._net_wm_state_fullscreen]
    } else {
        vec![]
    };

    wm.conn
        .change_property32(
            PropMode::REPLACE,
            window,
            wm.atoms._net_wm_state,
            AtomEnum::ATOM,
            &states,
        )
        .unwrap();

    let intent = retile(wm);
    map_intent(wm, intent);
}

#[allow(dead_code)]
#[allow(unused_variables)]
pub fn set_max(wm: &mut WM, window: Window, max: bool) {
    todo!()
}

fn configure_inner(
    wm: &mut WM,
    window: Window,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    border_weight: u32,
) {
    if w == 0 || h == 0 {
        return;
    }
    if w <= border_weight * 2 || h <= border_weight * 2 {
        return;
    }
    wm.conn
        .configure_window(
            window,
            &ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(w - border_weight * 2)
                .height(h - border_weight * 2)
                .border_width(border_weight),
        )
        .unwrap();
}

fn configure(wm: &mut WM, window: Window, x: i32, y: i32, w: u32, h: u32) {
    let border_weight = wm.config.total_border_weight();
    configure_inner(wm, window, x, y, w, h, border_weight as u32);
}

fn configure_borderless(wm: &mut WM, window: Window, x: i32, y: i32, w: u32, h: u32) {
    configure_inner(wm, window, x, y, w, h, 0);
}

pub fn move_floating(wm: &mut WM, window: Window, dir: FourDir, delta: u16) {
    if !wm.state.floating_windows.contains_key(&window) {
        return;
    }

    if let Some(rect) = wm.state.floating_windows_mut().get_mut(&window) {
        let delta = delta as i32;
        match dir {
            FourDir::Left => rect.x -= delta,
            FourDir::Right => rect.x += delta,
            FourDir::Up => rect.y -= delta,
            FourDir::Down => rect.y += delta,
        }
    }

    let intent = retile(wm);
    map_intent(wm, intent);

    warp_to_window(wm, window);
}

pub fn resize_floating(wm: &mut WM, window: Window, dir: FourDir, delta: i16) {
    let delta = delta as i32;
    if let Some(rect) = wm.state.floating_windows_mut().get_mut(&window) {
        match dir {
            FourDir::Right => {
                rect.w = (rect.w as i32 + delta).max(1) as u32;
            }
            FourDir::Left => {
                let new_w = (rect.w as i32 + delta).max(1) as u32;
                rect.x -= new_w as i32 - rect.w as i32;
                rect.w = new_w;
            }
            FourDir::Down => {
                rect.h = (rect.h as i32 + delta).max(1) as u32;
            }
            FourDir::Up => {
                let new_h = (rect.h as i32 + delta).max(1) as u32;
                rect.y -= new_h as i32 - rect.h as i32;
                rect.h = new_h;
            }
        }
    }

    let intent = retile(wm);
    map_intent(wm, intent);
}

pub fn read_struts(wm: &mut WM, window: Window) -> Option<StrutPartial> {
    let partial = wm
        .conn
        .get_property(
            false,
            window,
            wm.atoms._net_wm_strut_partial,
            AtomEnum::CARDINAL,
            0,
            12,
        )
        .ok()?
        .reply()
        .ok()?;

    if let Some(res) = partial.value32().map(|vals| {
        let v: Vec<u32> = vals.collect::<Vec<u32>>();
        StrutPartial {
            left: v[0],
            right: v[1],
            top: v[2],
            bottom: v[3],
            left_start_y: v[4],
            left_end_y: v[5],
            right_start_y: v[6],
            right_end_y: v[7],
            top_start_y: v[8],
            top_end_y: v[9],
            bottom_start_y: v[10],
            bottom_end_y: v[11],
        }
    }) {
        return Some(res);
    }

    let legacy = wm
        .conn
        .get_property(
            false,
            window,
            wm.atoms._net_wm_strut,
            AtomEnum::CARDINAL,
            0,
            4,
        )
        .ok()?
        .reply()
        .ok()?;

    legacy.value32().map(|vals| {
        let v: Vec<u32> = vals.collect::<Vec<u32>>();
        StrutPartial {
            left: v[0],
            right: v[1],
            top: v[2],
            bottom: v[3],
            ..Default::default()
        }
    })
}

pub fn switch_layout<T>(wm: &mut WM, layout: T)
where
    T: AsRef<str>,
{
    wm.state.active_layout = layout.as_ref().to_string();

    let intent = retile(wm);
    map_intent(wm, intent);
}

pub fn next_layout(wm: &mut WM) {
    let keys: Vec<String> = wm.layouts.keys().cloned().collect();

    if !keys.is_empty() {
        let i = keys
            .iter()
            .position(|k| k == &wm.state.active_layout)
            .unwrap_or(0);

        let next_key = &keys[wrap_next(i, keys.len())];

        switch_layout(wm, next_key);
    }
}

pub fn prev_layout(wm: &mut WM) {
    let keys: Vec<String> = wm.layouts.keys().cloned().collect();

    if !keys.is_empty() {
        let i = keys
            .iter()
            .position(|k| k == &wm.state.active_layout)
            .unwrap_or(0);

        let next_key = &keys[wrap_prev(i, keys.len())];

        switch_layout(wm, next_key);
    }
}
