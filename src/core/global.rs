// gcal-global.c
//
// Copyright 2023 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

//! C records the main `GThread` in a library constructor. On Linux the main thread's
//! kernel id equals the process id, so no constructor is needed.

/// Kernel thread id of the main thread.
pub fn gcal_get_main_thread() -> libc::pid_t {
    // SAFETY: getpid() has no preconditions.
    unsafe { libc::getpid() }
}

/// `GCAL_IS_MAIN_THREAD()` from gcal-core-macros.h.
pub fn is_main_thread() -> bool {
    // SAFETY: gettid() has no preconditions.
    unsafe { libc::gettid() == gcal_get_main_thread() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_threads_are_not_main() {
        crate::testing::init();

        assert!(!std::thread::spawn(is_main_thread).join().unwrap());
    }
}

/// `GCAL_IS_MAIN_THREAD()` (gcal-core-macros.h). Under `cargo test` this is false, since the
/// test harness runs tests off the process main thread.
pub fn gcal_is_main_thread() -> bool {
    is_main_thread()
}
