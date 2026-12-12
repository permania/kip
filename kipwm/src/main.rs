#![warn(clippy::todo)]

use kipwm::wm;

fn main() {
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
    }

    wm::setup::run();
}
