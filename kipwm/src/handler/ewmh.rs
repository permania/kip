use x11rb::{
    connection::Connection,
    protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window},
};

macro_rules! define_atoms {
    ($($name:ident),* $(,)?) => {

        pub struct Atoms {
            $(pub $name: Atom,)*
        }

        impl Atoms {
            pub fn new(conn: &impl Connection) -> Self {
                Self {
                    $($name: intern(conn, stringify!($name).to_uppercase().as_bytes()),)*
                }
            }
        }
    };
}

define_atoms![
    wm_protocols,
    wm_delete_window,
    utf8_string,
    _net_supporting_wm_check,
    _net_supported,
    _net_number_of_desktops,
    _net_current_desktop,
    _net_desktop_names,
    _net_wm_name,
    _net_wm_strut,
    _net_wm_strut_partial,
    _net_wm_state_fullscreen,
    _net_wm_state,
    _net_active_window,
    _net_wm_window_type,
    _net_wm_window_type_dialog,
    _net_wm_window_type_utility,
    _net_wm_window_type_splash,
    _net_wm_window_type_toolbar,
    _net_wm_window_type_dock,
];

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
