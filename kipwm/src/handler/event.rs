use std::{
    io::{self, Read, Write},
    os::fd::AsFd,
};

use nix::{
    errno::Errno,
    poll::PollTimeout,
    sys::epoll::{Epoll, EpollCreateFlags, EpollEvent, EpollFlags},
};
use x11rb::{
    connection::Connection,
    properties::WmSizeHints,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ConfigWindow, ConfigureRequestEvent,
            ConnectionExt, EventMask, NotifyDetail, NotifyMode,
        },
    },
};

use super::{
    ewmh,
    wm::{
        Response, WM,
        focus::{focus_and_warp, focus_window, is_mapped},
        ipc,
        layout::{map_intent, read_struts, retile, set_fullscreen},
    },
};
use crate::{
    config::{ksn_reader::WMConfig, layout::rhai::Rect},
    wm::focus::with_no_enter_mask,
};

pub fn event_loop(wm: &mut WM) {
    let epoll = Epoll::new(EpollCreateFlags::empty()).expect("failed to create epoll");

    epoll
        .add(wm.conn.stream(), EpollEvent::new(EpollFlags::EPOLLIN, 0))
        .expect("failed to add event");

    epoll
        .add(
            wm.ipc_listener.as_fd(),
            EpollEvent::new(EpollFlags::EPOLLIN, 0),
        )
        .expect("failed to add event");

    let mut events = vec![EpollEvent::empty(); 10];

    loop {
        while let Some(event) = wm.conn.poll_for_event().unwrap() {
            match event {
                Event::Error(e) => eprintln!("error: {:?}", e),
                Event::MapRequest(e) => {
                    let window = e.window;

                    let Some(attrs) = wm
                        .conn
                        .get_window_attributes(e.window)
                        .ok()
                        .and_then(|c| c.reply().ok())
                    else {
                        continue;
                    };

                    if attrs.override_redirect {
                        continue;
                    }

                    let is_dock = ewmh::atom_in_property(
                        wm.conn,
                        window,
                        wm.atoms._net_wm_window_type,
                        wm.atoms._net_wm_window_type_dock,
                    );

                    let size_hints = WmSizeHints::get_normal_hints(wm.conn, window)
                        .unwrap()
                        .reply()
                        .unwrap();

                    let (min, max) = size_hints
                        .map(|s| (s.min_size, s.max_size))
                        .unwrap_or((None, None));

                    let is_fixed_size = min.is_some() && min == max;

                    let is_floating = [
                        wm.atoms._net_wm_window_type_dialog,
                        wm.atoms._net_wm_window_type_utility,
                        wm.atoms._net_wm_window_type_splash,
                        wm.atoms._net_wm_window_type_toolbar,
                    ]
                    .iter()
                    .any(|&a| {
                        ewmh::atom_in_property(wm.conn, window, wm.atoms._net_wm_window_type, a)
                    }) || is_fixed_size;

                    if let Some(s) = read_struts(wm, window) {
                        wm.state.active_struts.insert(window, s);
                        let intent = retile(wm);
                        map_intent(wm, intent);
                    }

                    if is_dock {
                        wm.conn.map_window(window).unwrap();
                        wm.conn.flush().unwrap();
                        continue;
                    }

                    if is_floating {
                        wm.state.floating_windows.insert(
                            window,
                            if let Some(&rect) = wm.state.floating_rects_saved.get(&window) {
                                rect
                            } else {
                                let default = Rect::default_float(wm);

                                let w = match min {
                                    Some(m) => m.0 as u32,
                                    None => default.w,
                                };

                                let h = match min {
                                    Some(m) => m.1 as u32,
                                    None => default.h,
                                };

                                Rect { w, h, ..default }
                            },
                        );
                    }

                    if !wm.state.window_exists(window) {
                        wm.state.windows_mut().push(window);
                    }

                    _ = wm.conn.change_window_attributes(
                        window,
                        &ChangeWindowAttributesAux::new().event_mask(EventMask::ENTER_WINDOW),
                    );

                    let prev_focused = wm.state.focused();

                    with_no_enter_mask(wm, |wm| {
                        let intent = retile(wm);
                        map_intent(wm, intent);

                        if is_mapped(wm, window) {
                            focus_and_warp(wm, window);
                        } else if let Some(p) = prev_focused {
                            focus_and_warp(wm, p);
                        }
                    });

                    wm.conn.flush().unwrap();
                }
                Event::UnmapNotify(e) => {
                    if wm.ignore_unmaps.remove(&e.window) {
                        continue;
                    }

                    if !wm.state.window_exists(e.window) {
                        continue;
                    }

                    let was_focused = wm.state.focused() == Some(e.window);
                    let killed_idx = wm.state.windows().iter().position(|&w| w == e.window);

                    wm.state.remove_window_everywhere(e.window);

                    with_no_enter_mask(wm, |wm| {
                        let intent = retile(wm);
                        map_intent(wm, intent);

                        if was_focused {
                            let next = killed_idx
                                .and_then(|idx| {
                                    let windows = wm.state.windows();
                                    windows.get(idx).copied().or_else(|| {
                                        idx.checked_sub(1).and_then(|i| windows.get(i).copied())
                                    })
                                })
                                .or_else(|| wm.state.windows().last().copied());

                            if let Some(next) = next {
                                focus_and_warp(wm, next);
                            } else {
                                wm.state.clear_focused(wm.conn, &wm.screen, &wm.atoms);
                            }
                        }
                    });

                    wm.conn
                        .clear_area(false, wm.screen.root, 0, 0, 0, 0)
                        .unwrap();
                    wm.conn.flush().unwrap();
                }
                Event::ConfigureRequest(e) => {
                    let window = e.window;

                    fn get_rect(wm: &WM, default: Rect, e: ConfigureRequestEvent) -> Rect {
                        let border = wm.config.total_border_weight() as u32 * 2;

                        let x = e
                            .value_mask
                            .contains(ConfigWindow::X)
                            .then_some(e.x as i32)
                            .unwrap_or(default.x);
                        let y = e
                            .value_mask
                            .contains(ConfigWindow::Y)
                            .then_some(e.y as i32)
                            .unwrap_or(default.y);
                        let w = e
                            .value_mask
                            .contains(ConfigWindow::WIDTH)
                            .then_some(e.width as u32 + border)
                            .unwrap_or(default.w);
                        let h = e
                            .value_mask
                            .contains(ConfigWindow::HEIGHT)
                            .then_some(e.height as u32 + border)
                            .unwrap_or(default.h);

                        Rect { x, y, w, h }
                    }

                    if wm.state.window_exists(window) {
                        if wm.state.floating_windows().contains_key(&window) {
                            let rect = get_rect(
                                wm,
                                wm.state.floating_windows.get(&window).copied().unwrap(),
                                e,
                            );
                            wm.state.floating_windows_mut().insert(window, rect);
                        } else {
                            continue;
                        }
                    } else {
                        let rect = get_rect(
                            wm,
                            if let Some(r) = wm.state.floating_rects_saved.get(&window).copied() {
                                r
                            } else {
                                Rect::default_float(wm)
                            },
                            e,
                        );
                        wm.state.floating_rects_saved.insert(window, rect);
                    }

                    with_no_enter_mask(wm, |wm| {
                        let intent = retile(wm);
                        map_intent(wm, intent);
                    });
                }
                Event::DestroyNotify(e) => {
                    wm.state.remove_window_everywhere(e.window);

                    let intent = retile(wm);
                    map_intent(wm, intent);
                }
                Event::EnterNotify(e) => {
                    if e.mode == NotifyMode::NORMAL && e.detail != NotifyDetail::INFERIOR {
                        focus_window(wm, Some(e.event));
                        wm.conn.flush().unwrap();
                    }
                }
                Event::ClientMessage(e) => {
                    dbg!("clientmessage: ", e);
                    let type_name = wm
                        .conn
                        .get_atom_name(e.type_)
                        .unwrap()
                        .reply()
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_default();
                    let d = e.data.as_data32();
                    let a1 = wm
                        .conn
                        .get_atom_name(d[1])
                        .unwrap()
                        .reply()
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_default();
                    let a2 = wm
                        .conn
                        .get_atom_name(d[2])
                        .unwrap()
                        .reply()
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_default();
                    eprintln!(
                        "CLIENTMESSAGE: window={} type={} action={} prop1={} prop2={} source={}",
                        e.window, type_name, d[0], a1, a2, d[3]
                    );

                    let d = e.data.as_data32();
                    let action = d[0];

                    if d[1] == wm.atoms._net_wm_state_fullscreen
                        || d[2] == wm.atoms._net_wm_state_fullscreen
                    {
                        let is_fullscreen = wm.state.fullscreen_windows().contains(&e.window);
                        let should_be_fullscreen = match action {
                            0 => false,
                            1 => true,
                            2 => !is_fullscreen,
                            _ => is_fullscreen,
                        };

                        dbg!(should_be_fullscreen, is_fullscreen);

                        if should_be_fullscreen != is_fullscreen {
                            set_fullscreen(wm, e.window, should_be_fullscreen);
                        }
                    }
                }
                Event::PropertyNotify(e) => {
                    if e.atom == wm.atoms._net_wm_strut_partial || e.atom == wm.atoms._net_wm_strut
                    {
                        match read_struts(wm, e.window) {
                            Some(s) => {
                                wm.state.active_struts.insert(e.window, s);
                            }
                            None => {
                                wm.state.active_struts.remove(&e.window);
                            }
                        }

                        let intent = retile(wm);
                        map_intent(wm, intent);
                    }
                }
                e => eprintln!("event: {:?}", e),
            }

            wm.conn.flush().unwrap();
        }

        match wm.ipc_listener.accept() {
            Ok((mut stream, _)) => {
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).unwrap();
                let buf = &buf[..n];

                match ipc::handle_message(buf, wm) {
                    Ok(act) => {
                        act.execute(wm);
                        wm.conn.flush().unwrap();
                        stream.write_all(&[Response::Ok as u8]).unwrap();
                    }
                    Err(code) => {
                        stream.write_all(&[code as u8]).unwrap();
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => eprintln!("ipc error: {e}"),
        }

        loop {
            match epoll.wait(&mut events, PollTimeout::NONE) {
                Ok(_) => break,
                Err(Errno::EINTR) => continue,
                Err(e) => panic!("Epoll wait failed: {e}"),
            }
        }
    }
}
