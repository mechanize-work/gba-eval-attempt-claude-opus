#![allow(clippy::missing_safety_doc)]
#![allow(clippy::too_many_arguments)]

use std::cell::UnsafeCell;

pub mod apu;
pub mod bus;
pub mod cpu;
pub mod dma;
pub mod gba;
pub mod keypad;
pub mod ppu;
pub mod scheduler;
pub mod timer;

use gba::Gba;

const ROM_BUFFER_SIZE: usize = 32 * 1024 * 1024;

struct State {
    rom: Vec<u8>,
    gba: Option<Box<Gba>>,
    framebuffer: Box<[u32; 240 * 160]>,
    audio: Vec<i16>,
}

impl State {
    fn new() -> Self {
        State {
            rom: vec![0u8; ROM_BUFFER_SIZE],
            gba: None,
            framebuffer: Box::new([0xFF000000u32; 240 * 160]),
            audio: Vec::with_capacity(32768),
        }
    }
}

struct StateCell(UnsafeCell<Option<State>>);
unsafe impl Sync for StateCell {}

static STATE: StateCell = StateCell(UnsafeCell::new(None));

#[allow(clippy::mut_from_ref)]
unsafe fn state() -> &'static mut State {
    let opt = &mut *STATE.0.get();
    if opt.is_none() {
        *opt = Some(State::new());
    }
    opt.as_mut().unwrap()
}

#[no_mangle]
pub unsafe extern "C" fn emu_init() -> i32 {
    let _ = state();
    1
}

#[no_mangle]
pub unsafe extern "C" fn emu_rom_buffer() -> *mut u8 {
    state().rom.as_mut_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn emu_load_rom(len: i32) -> i32 {
    let s = state();
    if len < 0 || (len as usize) > ROM_BUFFER_SIZE {
        return 0;
    }
    let rom_data = s.rom[..len as usize].to_vec();
    let mut gba = Box::new(Gba::new(rom_data));
    gba.reset();
    s.gba = Some(gba);
    s.audio.clear();
    1
}

#[no_mangle]
pub unsafe extern "C" fn emu_reset() -> i32 {
    let s = state();
    if let Some(gba) = s.gba.as_mut() {
        gba.reset();
        s.audio.clear();
        return 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn emu_set_keys(k: u32) {
    let s = state();
    if let Some(gba) = s.gba.as_mut() {
        gba.set_keys(k);
    }
}

#[no_mangle]
pub unsafe extern "C" fn emu_run_frame() {
    let s = state();
    if let Some(gba) = s.gba.as_mut() {
        // Drain audio at the start of frame so emu_audio_samples returns
        // exactly the samples produced this frame.
        s.audio.clear();
        gba.run_frame(&mut s.framebuffer, &mut s.audio);
    }
}

#[no_mangle]
pub unsafe extern "C" fn emu_framebuffer() -> *mut u32 {
    state().framebuffer.as_mut_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn emu_audio_buffer() -> *mut i16 {
    state().audio.as_mut_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn emu_audio_samples() -> i32 {
    let s = state();
    (s.audio.len() / 2) as i32
}

#[no_mangle]
pub unsafe extern "C" fn emu_audio_rate() -> i32 {
    32768
}
