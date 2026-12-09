//! Pure embedded HAL for RISC-V targets running on remu.
//!
//! Provides UART 16550, SiFive test finisher exit, CLINT timer,
//! heap init via embedded-alloc, and M-mode trap handlers.
//!
//! Only compiles for `riscv32*` / `riscv64*` targets; for host support
//! use the parent [`remu_hal`] crate which wraps this one.

#![cfg(target_os = "none")]
#![allow(dead_code, unreachable_pub)]
#![no_std]
#![feature(alloc_error_handler)]

extern crate alloc;
extern crate panic_halt;

remu_macro::mod_prv!(
    addresses, app_args, arm, bench, cpu, display, heap, scan, motion, time, trap, uart, exit
);
remu_macro::mod_pub!(i2c, mailbox, timer);

pub use alloc::{boxed::Box, string::String, vec::Vec};
pub use app_args::app_args;
pub use arm::{
    ARM_QPOS_MAX, ARM_TARGETS_MAX, armview_alive, commit, read_commits, read_nq, read_nu,
    read_qpos, read_time, read_timestep, set_steps, set_target,
};
pub use bench::{bench_start, bench_stop};
pub use display::{
    DisplaySize, FB_BASE, FB_HEIGHT, FB_WIDTH, KeyState, MouseState, display_alive, fb_base,
    frame_done, put_pixel, read_disp_h, read_disp_size, read_disp_w, read_key, read_key_buttons,
    read_key_code, read_key_down, read_key_kind_raw, read_key_seq, read_key_text, read_key_valid,
    read_mouse, read_mouse_buttons, read_mouse_x, read_mouse_y,
};
pub use exit::{exit_failure, exit_success};
pub use heap::init;
pub use motion::{
    MOTION_BLOCKED, MOTION_MAX_POINTS, MOTION_PENDING, MOTION_REACHED, MOTION_RUNNING,
    MOTION_UNREACHABLE, MotionPath, read_motion, write_motion_ack, write_motion_status,
};
pub use riscv_rt::entry;
pub use scan::{
    SCAN_RAYS_MAX, read_angle_incr, read_angle_min, read_n_rays, read_origin_x, read_origin_y,
    read_origin_z, read_range, read_range_max, read_scan_seq,
};
pub use time::{MTIME_TICK_HZ, mtimecmp, read_mtime, set_mtimecmp};
pub use uart::Uart16550;
