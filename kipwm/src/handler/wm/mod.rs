use std::{
    collections::{HashMap, HashSet},
    os::unix::net::UnixListener,
};

use indexmap::IndexMap;
use kiplib::config::rc::Config;
use rhai::{AST, Engine};
use x11rb::{
    protocol::xproto::{AtomEnum, PropMode, Screen, Window},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::ewmh::Atoms;
use crate::config::{
    defaults::DEFAULT_LAYOUT_SRC,
    layout::{reader::EngineSetup, rhai::Rect},
};

pub mod action;
pub mod focus;
pub mod ipc;
pub mod layout;
pub mod setup;

type WindowSet = Vec<Window>;

pub enum Message {
    Kill,
    Focus { dir: u8, mode: u8 },
    Switch { tag: u8 },
    Follow { tag: u8 },
    Layout { name: String },
    RelLayout { prev: bool },
    SetMax { max: bool },
    ToggleMax,
    SetFloat { float: bool },
    ToggleFloat,
    Move { dir: FloatingDir, delta: u16 },
    Resize { dir: FloatingDir, delta: i16 },
}

#[derive(Debug)]
#[repr(u8)]
pub enum Response {
    Ok = 0x00,
    Bad = 0x01,
    NoLayout = 0x02,
}

#[derive(clap::ValueEnum, Debug, Clone, Copy)]
pub enum FloatingDir {
    Up = 0x00,
    Down = 0x01,
    Left = 0x02,
    Right = 0x03,
}

impl TryFrom<u8> for FloatingDir {
    type Error = Response;

    fn try_from(byte: u8) -> Result<Self, Self::Error> {
        match byte {
            0x00 => Ok(FloatingDir::Up),
            0x01 => Ok(FloatingDir::Down),
            0x02 => Ok(FloatingDir::Left),
            0x03 => Ok(FloatingDir::Right),
            _ => Err(Response::Bad),
        }
    }
}

#[derive(Default)]
pub struct Tag {
    windows: WindowSet,
    focused: Option<Window>,
}

#[derive(Clone, Debug)]
pub struct LayoutEntry {
    pub func_name: String,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct StrutPartial {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
    #[allow(dead_code)]
    left_start_y: u32,
    #[allow(dead_code)]
    left_end_y: u32,
    #[allow(dead_code)]
    right_start_y: u32,
    #[allow(dead_code)]
    right_end_y: u32,
    #[allow(dead_code)]
    top_start_y: u32,
    #[allow(dead_code)]
    top_end_y: u32,
    #[allow(dead_code)]
    bottom_start_y: u32,
    #[allow(dead_code)]
    bottom_end_y: u32,
}

pub struct WM<'a> {
    pub conn: &'a RustConnection,
    pub screen: Screen,
    pub state: WMState,
    pub ignore_unmaps: HashSet<Window>,
    pub ipc_listener: UnixListener,
    pub layouts: IndexMap<String, LayoutEntry>,
    pub config: Config,
    pub atoms: Atoms,
}

pub struct WMState {
    pub tags: [Tag; 8],
    pub fullscreen_windows: HashSet<Window>,
    pub floating_windows: HashMap<Window, Rect>,
    pub floating_rects_saved: HashMap<Window, Rect>,
    pub active_struts: HashMap<Window, StrutPartial>,
    pub active_tag: usize,
    pub active_layout: String,
    pub engine: Engine,
    pub layout_ast: AST,
}

impl WMState {
    pub fn new(mut engine: Engine) -> Self {
        engine.setup();

        dbg!("ENGINE SETUP HERE");

        let default_ast = engine
            .compile(DEFAULT_LAYOUT_SRC)
            .expect("default layout must always compile");

        for func in default_ast.iter_functions() {
            println!(
                "Function: {} with {} parameters",
                func.name,
                func.params.len()
            );
        }

        Self {
            tags: Default::default(),
            fullscreen_windows: Default::default(),
            floating_windows: Default::default(),
            floating_rects_saved: Default::default(),
            active_struts: Default::default(),
            active_tag: 0,
            active_layout: String::new(),
            engine,
            layout_ast: default_ast,
        }
    }

    pub fn windows(&self) -> &WindowSet {
        &self.tags[self.active_tag].windows
    }

    pub fn fullscreen_windows(&self) -> &HashSet<Window> {
        &self.fullscreen_windows
    }

    pub fn fullscreen_windows_tag(&self) -> HashSet<Window> {
        self.fullscreen_windows
            .iter()
            .copied()
            .filter(|w| self.windows().contains(w))
            .collect::<HashSet<Window>>()
    }

    pub fn fullscreen_windows_mut(&mut self) -> &mut HashSet<Window> {
        &mut self.fullscreen_windows
    }

    pub fn floating_windows(&self) -> &HashMap<Window, Rect> {
        &self.floating_windows
    }

    pub fn floating_windows_tag(&self) -> HashMap<Window, Rect> {
        self.floating_windows
            .iter()
            .filter(|(w, _)| self.windows().contains(w))
            .map(|(&w, &rect)| (w, rect))
            .collect::<HashMap<Window, Rect>>()
    }

    pub fn floating_windows_mut(&mut self) -> &mut HashMap<Window, Rect> {
        &mut self.floating_windows
    }

    pub fn windows_mut(&mut self) -> &mut WindowSet {
        &mut self.tags[self.active_tag].windows
    }

    pub fn window_to_tag(&mut self, window: Window, tag: usize) {
        self.tags[tag].windows.push(window)
    }

    pub fn window_exists(&self, window: Window) -> bool {
        self.tags.iter().any(|t| t.windows.contains(&window))
    }

    pub fn remove_window_everywhere(&mut self, window: Window) {
        dbg!(window);

        _ = self.active_struts.remove(&window);
        _ = self.floating_rects_saved.remove(&window);
        self.fullscreen_windows_mut().retain(|&w| w != window);
        self.floating_windows_mut().retain(|&k, _| k != window);
        for tag in self.tags.iter_mut() {
            tag.windows.retain(|&w| w != window);
            if let Some(w) = tag.focused
                && w == window
            {
                tag.focused = None;
            }
        }
    }

    pub fn remove_window_in_tag(&mut self, window: Window) {
        self.windows_mut().retain(|&w| w != window);
    }

    pub fn focused(&self) -> Option<Window> {
        self.tags[self.active_tag].focused
    }

    fn set_focused(
        &mut self,
        conn: &RustConnection,
        screen: &Screen,
        atoms: &Atoms,
        set: Option<Window>,
    ) {
        if let Err(e) = conn.change_property32(
            PropMode::REPLACE,
            screen.root,
            atoms._net_active_window,
            AtomEnum::WINDOW,
            &[set.unwrap_or(0)],
        ) {
            eprintln!("{:?}", e)
        }

        self.tags[self.active_tag].focused = set;
    }

    pub fn clear_focused(
        &mut self,
        conn: &RustConnection,
        screen: &Screen,
        atoms: &Atoms,
    ) {
        if let Err(e) = conn.change_property32(
            PropMode::REPLACE,
            screen.root,
            atoms._net_active_window,
            AtomEnum::WINDOW,
            &[0],
        ) {
            eprintln!("{:?}", e)
        }

        self.tags[self.active_tag].focused = None;
    }

    pub fn bounds(&self, screen: Rect) -> Rect {
        let (mut left, mut right, mut top, mut bottom) = (0u32, 0u32, 0u32, 0u32);
        for s in self.active_struts.values() {
            left = left.max(s.left);
            right = right.max(s.right);
            top = top.max(s.top);
            bottom = bottom.max(s.bottom);
        }

        Rect {
            x: screen.x + left as i32,
            y: screen.y + top as i32,
            w: screen.w.saturating_sub(left + right),
            h: screen.h.saturating_sub(top + bottom),
        }
    }
}

impl Default for WMState {
    fn default() -> Self {
        Self::new(Engine::new())
    }
}
