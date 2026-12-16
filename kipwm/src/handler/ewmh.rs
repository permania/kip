use x11rb::{
    connection::Connection,
    protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window},
};

pub struct Atoms {
    pub wm_protocols: Atom,
    pub wm_delete_window: Atom,
    pub utf8_string: Atom,
    pub _net_supporting_wm_check: Atom,
    pub _net_number_of_desktops: Atom,
    pub _net_current_desktop: Atom,
    pub _net_desktop_names: Atom,
    pub _net_wm_name: Atom,
    pub _net_wm_strut: Atom,
    pub _net_wm_strut_partial: Atom,
    pub _net_wm_state_fullscreen: Atom,
    pub _net_wm_state: Atom,

    pub _net_wm_window_type: Atom,
    pub _net_wm_window_type_dialog: Atom,
    pub _net_wm_window_type_utility: Atom,
    pub _net_wm_window_type_splash: Atom,
    pub _net_wm_window_type_toolbar: Atom,
    pub _net_wm_window_type_dock: Atom,
}

impl Atoms {
    pub fn new(conn: &impl Connection) -> Self {
        Self {
            wm_protocols: intern(conn, b"WM_PROTOCOLS"),
            wm_delete_window: intern(conn, b"WM_DELETE_WINDOW"),
            utf8_string: intern(conn, b"utf8_string"),
            _net_supporting_wm_check: intern(conn, b"_NET_SUPPORTING_WM_CHECK"),
            _net_number_of_desktops: intern(conn, b"_NET_NUMBER_OF_DESKTOPS"),
            _net_current_desktop: intern(conn, b"_NET_CURRENT_DESKTOP"),
            _net_desktop_names: intern(conn, b"_NET_DESKTOP_NAMES"),
            _net_wm_name: intern(conn, b"_NET_WM_NAME"),
            _net_wm_strut: intern(conn, b"_NET_WM_STRUT"),
            _net_wm_strut_partial: intern(conn, b"_NET_WM_STRUT_PARTIAL"),
            _net_wm_state_fullscreen: intern(conn, b"_NET_WM_STATE_FULLSCREEN"),
            _net_wm_state: intern(conn, b"_NET_WM_STATE"),

            _net_wm_window_type: intern(conn, b"_NET_WM_WINDOW_TYPE"),
            _net_wm_window_type_dock: intern(conn, b"_NET_WM_WINDOW_TYPE_DOCK"),
            _net_wm_window_type_dialog: intern(conn, b"_NET_WM_WINDOW_TYPE_DIALOG"),
            _net_wm_window_type_utility: intern(conn, b"_NET_WM_WINDOW_TYPE_UTILITY"),
            _net_wm_window_type_splash: intern(conn, b"_NET_WM_WINDOW_TYPE_SPLASH"),
            _net_wm_window_type_toolbar: intern(conn, b"_NET_WM_WINDOW_TYPE_TOOLBAR"),
        }
    }
}

pub fn atom_in_property(
    conn: &impl Connection,
    window: Window,
    property: Atom,
    target: Atom,
) -> bool {
    conn.get_property(false, window, property, AtomEnum::ATOM, 0, 32)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|reply| reply.value32().into_iter().flatten().any(|a| a == target))
        .unwrap_or(false)
}

fn intern(conn: &impl Connection, name: &[u8]) -> Atom {
    conn.intern_atom(false, name)
        .expect("failed to send InternAtom request")
        .reply()
        .expect("failed to get InternAtom reply")
        .atom
}
