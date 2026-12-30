//! GStreamer, when it is installed. It is looked for while AgentMind runs, so that the app also starts without it.
#![expect(unsafe_code, reason = "a library that may not be there has no safe name")]

use super::{Act, Now};
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use libloading::{Library, Symbol};
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};

const MISSING: &str = "Videos and sounds play here once GStreamer is installed.";
const CANNOT: &str = "GStreamer cannot play this file.";

/// A larger frame is made smaller. It turns what a phone held on its side, and gives square pixels.
const PICTURES: &CStr = c"videoflip method=automatic ! videoconvert ! videoscale ! \
    appsink name=out max-buffers=1 drop=true \
    caps=video/x-raw,format=BGRA,pixel-aspect-ratio=1/1,width=[1,1600],height=[1,1600]";

const TIME: c_int = 3;
const STOPPED: c_int = 1;
const PAUSED: c_int = 3;
const PLAYING: c_int = 4;
const FLUSH_AND_ACCURATE: c_int = 1 | 2;
const FAILED: c_int = 0;
const DONE: c_int = 1;
const ENDED_OR_ERROR: c_int = 1 | 2;
const SECOND: f64 = 1e9;

type Any = *mut c_void;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *const c_char,
}

macro_rules! names {
    ($($library:ident { $($name:ident($($of:ty),*) $(-> $gives:ty)?;)* })*) => {
        struct Names { $($($name: Symbol<'static, unsafe extern "C" fn($($of),*) $(-> $gives)?>,)*)* }

        impl Names {
            /// # Safety
            /// The types have to be those of the libraries.
            unsafe fn load($($library: &'static Library),*) -> Result<Self, libloading::Error> {
                // SAFETY: as above.
                Ok(unsafe { Self { $($($name: $library.get(concat!(stringify!($name), "\0").as_bytes())?,)*)* } })
            }
        }
    };
}

names! {
    core {
        gst_init_check(*mut c_int, *mut Any, *mut *mut GError) -> c_int;
        gst_element_factory_make(*const c_char, *const c_char) -> Any;
        gst_parse_bin_from_description(*const c_char, c_int, *mut *mut GError) -> Any;
        gst_bin_get_by_name(Any, *const c_char) -> Any;
        gst_filename_to_uri(*const c_char, *mut *mut GError) -> *mut c_char;
        gst_util_set_object_arg(Any, *const c_char, *const c_char);
        gst_element_set_state(Any, c_int) -> c_int;
        gst_element_get_state(Any, *mut c_int, *mut c_int, u64) -> c_int;
        gst_element_query_position(Any, c_int, *mut i64) -> c_int;
        gst_element_query_duration(Any, c_int, *mut i64) -> c_int;
        gst_element_seek_simple(Any, c_int, c_int, i64) -> c_int;
        gst_element_get_bus(Any) -> Any;
        gst_bus_pop_filtered(Any, c_int) -> Any;
        gst_message_get_structure(Any) -> *const c_void;
        gst_message_parse_error(Any, *mut *mut GError, *mut *mut c_char);
        gst_sample_get_buffer(Any) -> Any;
        gst_sample_get_caps(Any) -> Any;
        gst_caps_get_structure(Any, u32) -> *const c_void;
        gst_structure_get_int(*const c_void, *const c_char, *mut c_int) -> c_int;
        gst_buffer_extract(Any, usize, *mut u8, usize) -> usize;
        gst_mini_object_unref(Any);
        gst_object_unref(Any);
    }
    app {
        gst_app_sink_try_pull_sample(Any, u64) -> Any;
        gst_app_sink_try_pull_preroll(Any, u64) -> Any;
    }
    glib {
        g_free(Any);
        g_error_free(*mut GError);
    }
}

/// Set once, because its types take any number of values, for which Rust has only this form.
type Set = unsafe extern "C" fn(Any, *const c_char, ...);

struct Gst {
    names: Names,
    set: Symbol<'static, Set>,
}

/// It stays loaded: GStreamer cannot be taken out of a program again.
fn gst() -> Option<&'static Gst> {
    static GST: OnceLock<Option<Gst>> = OnceLock::new();
    GST.get_or_init(|| {
        // SAFETY: the names of these files stand for one form of their functions, and those of GStreamer 1 have the types
        // above. Nothing is asked of it before it says that it has started.
        unsafe {
            let library = |name: &str| Library::new(name).ok().map(|library| &*Box::leak(Box::new(library)));
            let (core, app) = (library("libgstreamer-1.0.so.0")?, library("libgstapp-1.0.so.0")?);
            let (objects, glib) = (library("libgobject-2.0.so.0")?, library("libglib-2.0.so.0")?);
            let gst = Gst { names: Names::load(core, app, glib).ok()?, set: objects.get(b"g_object_set\0").ok()? };
            ((gst.names.gst_init_check)(null_mut(), null_mut(), null_mut()) != 0).then_some(gst)
        }
    })
    .as_ref()
}

/// Its thread is the only one that uses it.
pub struct System {
    gst: &'static Names,
    player: Any,
    sink: Any,
    bus: Any,
    opened: Cell<bool>,
    ended: Cell<bool>,
    size: Cell<Option<(f32, f32)>>,
}

impl System {
    pub fn open(file: &Path) -> Result<Self, String> {
        let Gst { names: gst, set } = gst().ok_or(MISSING)?;
        let file = CString::new(file.as_os_str().as_encoded_bytes()).map_err(|_| CANNOT)?;
        // SAFETY: every object is checked for null, and what is made here is either given to the player or freed in `drop`.
        unsafe {
            let player = (gst.gst_element_factory_make)(c"playbin".as_ptr(), null());
            // Without a place for the error it would give the rest when a part is missing.
            let mut error = null_mut();
            let pictures = (gst.gst_parse_bin_from_description)(PICTURES.as_ptr(), 1, &mut error);
            let uri = (gst.gst_filename_to_uri)(file.as_ptr(), null_mut());
            if player.is_null() || pictures.is_null() || uri.is_null() {
                // A part of GStreamer is not installed. The little that was made stays.
                return Err(MISSING.into());
            }
            let sink = (gst.gst_bin_get_by_name)(pictures, c"out".as_ptr());
            set(player, c"uri".as_ptr(), uri, c"video-sink".as_ptr(), pictures, null::<c_char>());
            (gst.g_free)(uri.cast());
            let bus = (gst.gst_element_get_bus)(player);
            (gst.gst_element_set_state)(player, PAUSED);
            let (opened, ended, size) = (Cell::new(false), Cell::new(false), Cell::new(None));
            Ok(Self { gst, player, sink, bus, opened, ended, size })
        }
    }

    pub fn act(&self, act: Act) {
        let gst = self.gst;
        // SAFETY: the player lives as long as this.
        unsafe {
            match act {
                Act::Play => _ = (gst.gst_element_set_state)(self.player, PLAYING),
                Act::Pause => _ = (gst.gst_element_set_state)(self.player, PAUSED),
                Act::Jump(to) => {
                    self.ended.set(false);
                    (gst.gst_element_seek_simple)(self.player, TIME, FLUSH_AND_ACCURATE, (to * SECOND) as i64);
                }
                Act::Mute(on) => {
                    let on = if on { c"true" } else { c"false" };
                    (gst.gst_util_set_object_arg)(self.player, c"mute".as_ptr(), on.as_ptr());
                }
            }
        }
    }

    pub fn look(&self) -> Result<Option<Now>, String> {
        self.hear()?;
        let gst = self.gst;
        // SAFETY: the player lives as long as this, and the numbers are written before they are read.
        unsafe {
            if !self.opened.get() {
                match (gst.gst_element_get_state)(self.player, null_mut(), null_mut(), 0) {
                    FAILED => return Err(CANNOT.into()),
                    DONE => self.opened.set(true),
                    _ => return Ok(None),
                }
            }
            let ask = |query: &Symbol<unsafe extern "C" fn(Any, c_int, *mut i64) -> c_int>| {
                let mut time = 0;
                if query(self.player, TIME, &mut time) == 0 { 0. } else { time as f64 / SECOND }
            };
            let (at, whole) = (ask(&gst.gst_element_query_position), ask(&gst.gst_element_query_duration));
            let frame = self.frame();
            Ok(Some(Now { at, whole, ended: self.ended.get(), size: self.size.get(), frame }))
        }
    }

    fn hear(&self) -> Result<(), String> {
        let gst = self.gst;
        // SAFETY: a message is freed once, after its words were copied. Only that of an error has more in it than its kind.
        unsafe {
            let message = (gst.gst_bus_pop_filtered)(self.bus, ENDED_OR_ERROR);
            if message.is_null() {
                return Ok(());
            }
            let ended = (gst.gst_message_get_structure)(message).is_null();
            let mut why = CANNOT.to_string();
            if !ended {
                let mut error = null_mut();
                (gst.gst_message_parse_error)(message, &mut error, null_mut());
                if !error.is_null() {
                    why = CStr::from_ptr((*error).message).to_string_lossy().into_owned();
                    (gst.g_error_free)(error);
                }
            }
            (gst.gst_mini_object_unref)(message);
            self.ended.set(ended);
            if ended { Ok(()) } else { Err(why) }
        }
    }

    fn frame(&self) -> Option<super::Frame> {
        let gst = self.gst;
        // SAFETY: the sample is freed once, and what is in it is not used after that. Of the bytes no more is copied than
        // there is room for.
        unsafe {
            let mut sample = (gst.gst_app_sink_try_pull_sample)(self.sink, 0);
            if sample.is_null() {
                sample = (gst.gst_app_sink_try_pull_preroll)(self.sink, 0);
            }
            if sample.is_null() {
                return None;
            }
            let about = (gst.gst_caps_get_structure)((gst.gst_sample_get_caps)(sample), 0);
            let (mut width, mut height) = (0, 0);
            (gst.gst_structure_get_int)(about, c"width".as_ptr(), &mut width);
            (gst.gst_structure_get_int)(about, c"height".as_ptr(), &mut height);
            let mut pixels = vec![0; width as usize * height as usize * 4];
            let buffer = (gst.gst_sample_get_buffer)(sample);
            let copied = (gst.gst_buffer_extract)(buffer, 0, pixels.as_mut_ptr(), pixels.len());
            (gst.gst_mini_object_unref)(sample);
            self.size.set(Some((width as f32, height as f32)));
            let pixels = RgbaImage::from_raw(width as u32, height as u32, pixels).filter(|_| copied > 0)?;
            Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
        }
    }
}

impl Drop for System {
    fn drop(&mut self) {
        // SAFETY: each was made in `open` and is freed once. It waits until the threads of the player have ended.
        unsafe {
            (self.gst.gst_element_set_state)(self.player, STOPPED);
            for object in [self.sink, self.bus, self.player] {
                (self.gst.gst_object_unref)(object);
            }
        }
    }
}
