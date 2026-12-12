use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
};

use clap::{Parser, Subcommand, ValueEnum};
use kipwm::wm::FloatingDir;

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct CliArgs {
    #[clap(subcommand)]
    op: Ops,
}

#[derive(Subcommand, Debug)]
enum Ops {
    /// Request for the WM to kill a window
    Kill,

    /// Request for the WM to change window focus
    Focus {
        /// Whether or not the focused window should follow the change in focus
        #[arg(long, short)]
        follow: bool,

        #[arg(value_enum)]
        action: FocusOpt,
    },

    /// Request for the WM to switch to a certain tag
    Tag {
        /// Whether or not the focused window should be moved to the new tag
        #[arg(long, short)]
        follow: bool,

        /// The tag to switch to
        #[arg()]
        idx: usize,
    },

    /// Request for the WM to switch layouts
    Layout {
        #[clap(subcommand)]
        op: LayoutOps,
    },

    /// Request for the WM to maximize or reduce a window
    Max {
        #[clap(subcommand)]
        op: MaxOps,
    },

    /// Request for the WM to float or un-float a window
    Float {
        #[clap(subcommand)]
        op: FloatOps,
    },

    /// Debug: Send a malformed command packet to test error handling
    Bad,
}

#[derive(Subcommand, Debug)]
enum MaxOps {
    /// Request for the WM to maximize or reduce a window
    Set {
        #[arg(action = clap::ArgAction::Set)]
        max: bool,
    },

    /// Request for the WM to toggle a window's maximized state
    Toggle,
}

#[derive(Subcommand, Debug)]
enum FloatOps {
    /// Request for the WM to float or un-float a window
    Set {
        #[arg(action = clap::ArgAction::Set)]
        float: bool,
    },

    /// Request for the WM to toggle a window's floating state
    Toggle,

    /// Move a floating window
    Move { dir: FloatingDir, delta: u16 },

    /// Resize a floating window
    Resize {
        dir: FloatingDir,

        #[arg(allow_hyphen_values = true)]
        delta: i16,
    },
}

#[derive(Subcommand, Debug)]
enum LayoutOps {
    /// Request for the WM to switch to a certain layout
    Set {
        #[arg(action = clap::ArgAction::Set)]
        name: String,
    },

    /// Request for the WM to switch to the next layout
    Next,

    /// Request for the WM to switch to the previous layout
    Prev,
}

#[derive(ValueEnum, Clone, Debug)]
enum FocusOpt {
    Next,
    Prev,
}

fn main() {
    let cli = CliArgs::parse();

    let cmd: Vec<u8> = {
        let mut res = Vec::new();
        match cli.op {
            Ops::Kill => res.extend([0x01]),
            Ops::Focus { follow, action } => res.extend([
                0x02,
                match action {
                    FocusOpt::Prev => 0x00,
                    FocusOpt::Next => 0x01,
                },
                if follow { 0x01 } else { 0x00 },
            ]),
            Ops::Tag { follow, idx } => {
                res.push(if follow { 0x04 } else { 0x03 });
                let idx = u8::try_from(idx).expect("tag out of range (0-255)");
                res.push(idx)
            }
            Ops::Layout { op } => match op {
                LayoutOps::Set { name } => {
                    res.push(0x05);
                    push_string(&mut res, &name);
                }
                LayoutOps::Next => {
                    res.extend([0x06, 0x00]);
                }
                LayoutOps::Prev => {
                    res.extend([0x06, 0x01]);
                }
            },
            Ops::Bad => res.push(0xFF),
            Ops::Max { op } => match op {
                MaxOps::Set { max } => res.extend([0x07, if max { 0x01 } else { 0x00 }]),
                MaxOps::Toggle => res.extend([0x08]),
            },
            Ops::Float { op } => match op {
                FloatOps::Set { float } => res.extend([0x09, if float { 0x01 } else { 0x00 }]),
                FloatOps::Toggle => res.extend([0x0a]),
                FloatOps::Move { dir, delta } => {
                    res.extend([0x0b, dir as u8 /* (up, down, left, right) */]);
                    res.extend_from_slice(&delta.to_le_bytes());
                }
                FloatOps::Resize { dir, delta } => {
                    res.extend([0x0c, dir as u8]);
                    res.extend_from_slice(&delta.to_le_bytes());
                }
            },
        }
        res
    };

    let resp = send("/tmp/kipwm.sock", &cmd);
    eprintln!("{:?}", resp);
    std::process::exit(resp[0].into());
}

fn send(path: &str, cmd: &[u8]) -> [u8; 1] {
    dbg!(&cmd);

    let mut stream = UnixStream::connect(path).expect("failed to connect");

    stream.write_all(cmd).expect("failed to write");

    let mut buf = [0u8; 1];
    stream
        .read_exact(&mut buf)
        .expect("failed to read response");

    buf
}

fn push_string(res: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len() as u16;

    res.extend_from_slice(&len.to_le_bytes());
    res.extend_from_slice(bytes);
}
