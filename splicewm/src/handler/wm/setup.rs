use std::collections::HashSet;

use x11rb::{
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
        PropMode, WindowClass,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::{WM, WMState};
use crate::{
    config::{ksn_reader::load_config, layout::reader::load_layout_config},
    handler::{event::event_loop, ewmh, wm::ipc},
};

pub fn run() {
    let (conn, screen_num) = x11rb::connect(None).unwrap();
    let mut wm = setup_wm(&conn, screen_num);

    event_loop(&mut wm);
}

fn setup_wm_struct<'a>(conn: &'a RustConnection, screen_num: usize) -> WM<'a> {
    let mut wm_state = WMState::default();
    let config = load_config().unwrap();
    if let Ok((ast, layouts)) = load_layout_config(&mut wm_state, &config) {
        wm_state.layout_ast = ast;
        wm_state.active_layout = layouts
            .keys()
            .next()
            .cloned()
            .expect("no valid layouts found in layout config");

        let setup = conn.setup();

        dbg!(&layouts);

        WM {
            conn,
            screen: setup.roots[screen_num].clone(),
            state: wm_state,
            ignore_unmaps: HashSet::new(),
            ipc_listener: ipc::open_socket(),
            layouts,
            config,
            atoms: ewmh::Atoms::new(conn),
        }
    } else {
        unimplemented!()
    }
}

fn setup_x11(wm: &mut WM) {
    wm.conn
        .change_window_attributes(
            wm.screen.root,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY),
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn
        .change_window_attributes(
            wm.screen.root,
            &ChangeWindowAttributesAux::new().background_pixel(wm.screen.black_pixel),
        )
        .unwrap();

    let wid = wm.conn.generate_id().unwrap();
    let waux = CreateWindowAux::new()
        .background_pixel(wm.screen.white_pixel)
        .event_mask(EventMask::EXPOSURE | EventMask::KEY_PRESS);

    wm.conn
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            wid,
            wm.screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::COPY_FROM_PARENT,
            wm.screen.root_visual,
            &waux,
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn
        .change_property32(
            PropMode::REPLACE,
            wm.screen.root,
            wm.atoms._net_supporting_wm_check,
            AtomEnum::WINDOW,
            &[wid],
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn
        .change_property32(
            PropMode::REPLACE,
            wid,
            wm.atoms._net_supporting_wm_check,
            AtomEnum::WINDOW,
            &[wid],
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn
        .change_property8(
            PropMode::REPLACE,
            wid,
            wm.atoms._net_wm_name,
            wm.atoms.utf8_string,
            "splice".as_bytes(),
        )
        .unwrap()
        .check()
        .unwrap();

    {
        wm.conn
            .change_property32(
                PropMode::REPLACE,
                wm.screen.root,
                wm.atoms._net_number_of_desktops,
                AtomEnum::CARDINAL,
                &[0x08],
            )
            .unwrap()
            .check()
            .unwrap();

        wm.conn
            .change_property32(
                PropMode::REPLACE,
                wm.screen.root,
                wm.atoms._net_current_desktop,
                AtomEnum::CARDINAL,
                &[0x00],
            )
            .unwrap()
            .check()
            .unwrap();

        wm.conn
            .change_property8(
                PropMode::REPLACE,
                wm.screen.root,
                wm.atoms._net_desktop_names,
                wm.atoms.utf8_string,
                &(1..=8)
                    .flat_map(|n| format!("{n}\0").into_bytes())
                    .collect::<Vec<u8>>(),
            )
            .unwrap()
            .check()
            .unwrap();
    }

    wm.conn
        .change_property32(
            PropMode::REPLACE,
            wm.screen.root,
            wm.atoms._net_active_window,
            AtomEnum::WINDOW,
            &[0],
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn
        .change_property32(
            PropMode::REPLACE,
            wm.screen.root,
            wm.atoms._net_supported,
            AtomEnum::ATOM,
            &[
                wm.atoms._net_supporting_wm_check,
                wm.atoms._net_wm_name,
                wm.atoms._net_number_of_desktops,
                wm.atoms._net_current_desktop,
                wm.atoms._net_desktop_names,
                wm.atoms._net_wm_strut,
                wm.atoms._net_wm_strut_partial,
                wm.atoms._net_wm_state,
                wm.atoms._net_wm_state_fullscreen,
                wm.atoms._net_wm_window_type,
            ],
        )
        .unwrap()
        .check()
        .unwrap();

    wm.conn.flush().unwrap();
}

fn setup_wm<'a>(conn: &'a RustConnection, screen_num: usize) -> WM<'a> {
    let mut wm = setup_wm_struct(conn, screen_num);
    setup_x11(&mut wm);
    wm
}
