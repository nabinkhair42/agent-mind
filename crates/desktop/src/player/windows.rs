//! Media Foundation, through the player that Windows gives to web pages.
#![expect(unsafe_code, reason = "the player of the system has no safe name")]

use super::{Act, Now};
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::transmute;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGR, IWICBitmap, IWICImagingFactory, WICBitmapCacheOnDemand,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineNotify,
    IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_READY_HAVE_CURRENT_DATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, HRESULT, Interface as _, PCSTR, Result as Res, implement, s, w};

const MISSING: &str = "Videos and sounds play here once the Media Feature Pack of Windows is installed.";
const CANNOT: &str = "Windows cannot play this kind of file.";
/// A larger frame is made smaller on its way to the window.
const LONGEST: f64 = 1600.;

/// It has to be there. What it hears is asked for in `look`.
#[implement(IMFMediaEngineNotify)]
struct Deaf;

impl IMFMediaEngineNotify_Impl for Deaf_Impl {
    fn EventNotify(&self, _: u32, _: usize, _: u32) -> Res<()> {
        Ok(())
    }
}

/// Its thread is the only one that uses it.
pub struct System {
    engine: IMFMediaEngine,
    pictures: IWICImagingFactory,
    /// What Windows draws each frame into, with its size.
    canvas: RefCell<Option<(IWICBitmap, [u32; 2])>>,
}

impl System {
    pub fn open(file: &Path) -> Result<Self, String> {
        // The path of a file as it is, because an address would need signs such as `%` written in another way.
        let file = BSTR::from(file.to_string_lossy().as_ref());
        // SAFETY: COM is started for this thread first, and the thread ends right after the player is dropped.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let settings = settings().ok_or(MISSING)?;
            let open = || {
                settings.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &IMFMediaEngineNotify::from(Deaf))?;
                settings.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
                let engines: IMFMediaEngineClassFactory =
                    CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
                let engine = engines.CreateInstance(0, &settings)?;
                let pictures = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let system = Self { engine, pictures, canvas: RefCell::new(None) };
                system.engine.SetSource(&file)?;
                Res::Ok(system)
            };
            open().map_err(|_| CANNOT.into())
        }
    }

    pub fn act(&self, act: Act) {
        // One that fails says so in the next `look`.
        // SAFETY: the player lives as long as this.
        let _ = unsafe {
            match act {
                Act::Play => self.engine.Play(),
                Act::Pause => self.engine.Pause(),
                Act::Jump(to) => self.engine.SetCurrentTime(to),
                Act::Mute(on) => self.engine.SetMuted(on),
            }
        };
    }

    pub fn look(&self) -> Result<Option<Now>, String> {
        let engine = &self.engine;
        // SAFETY: the player lives as long as this.
        unsafe {
            if engine.GetError().is_ok() {
                return Err(CANNOT.into());
            }
            if i32::from(engine.GetReadyState()) < MF_MEDIA_ENGINE_READY_HAVE_CURRENT_DATA.0 {
                return Ok(None);
            }
            let whole = engine.GetDuration();
            let size = engine.HasVideo().as_bool().then(|| self.size()).flatten();
            Ok(Some(Now {
                at: engine.GetCurrentTime(),
                whole: if whole.is_finite() { whole } else { 0. },
                ended: engine.IsEnded().as_bool(),
                size: size.map(|(width, height)| (width as f32, height as f32)),
                frame: size.and_then(|size| self.frame(size)),
            }))
        }
    }

    fn size(&self) -> Option<(f64, f64)> {
        let (mut height, mut wide, mut high) = (0, 0, 0);
        // SAFETY: the numbers live longer than the calls.
        unsafe {
            self.engine.GetNativeVideoSize(None, Some(&mut height)).ok()?;
            self.engine.GetVideoAspectRatio(Some(&mut wide), Some(&mut high)).ok()?;
        }
        let height = f64::from(height);
        (height > 0. && wide > 0 && high > 0).then(|| (height * f64::from(wide) / f64::from(high), height))
    }

    fn frame(&self, (width, height): (f64, f64)) -> Option<super::Frame> {
        let smaller = (LONGEST / width.max(height)).min(1.);
        let size = [width, height].map(|side| ((side * smaller) as u32).max(1));
        let [width, height] = size;
        let mut canvas = self.canvas.borrow_mut();
        // SAFETY: Windows gets a picture and a buffer of just the size that it is told.
        unsafe {
            let mut time = 0;
            // The safe form of this call does not tell "nothing new" from a new frame.
            let new = (self.engine.vtable().OnVideoStreamTick)(self.engine.as_raw(), &mut time);
            if new != S_OK {
                return None;
            }
            if canvas.as_ref().is_none_or(|(_, before)| *before != size) {
                let form = &GUID_WICPixelFormat32bppBGR;
                *canvas = Some((self.pictures.CreateBitmap(width, height, form, WICBitmapCacheOnDemand).ok()?, size));
            }
            let (canvas, _) = canvas.as_ref()?;
            let all = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            self.engine.TransferVideoFrame(canvas, None, &all, None).ok()?;
            let mut pixels = vec![0; (width * height * 4) as usize];
            canvas.CopyPixels(std::ptr::null(), width * 4, &mut pixels).ok()?;
            // The fourth byte means nothing to Windows here, and to the window how much shines through.
            pixels.iter_mut().skip(3).step_by(4).for_each(|solid| *solid = u8::MAX);
            Some(Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_raw(width, height, pixels)?)])))
        }
    }
}

impl Drop for System {
    fn drop(&mut self) {
        // SAFETY: nothing uses the player after this.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

/// Media Foundation is looked for only now: Windows N comes without it, and a program that names it in its list of
/// libraries does not start there.
///
/// # Safety
/// COM has to be started for this thread.
unsafe fn settings() -> Option<IMFAttributes> {
    // SAFETY: both functions have had these types since Windows 7, and the object is taken over only when it was made.
    unsafe {
        let library = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let named = |name: PCSTR| GetProcAddress(library, name);
        let start: unsafe extern "system" fn(u32, u32) -> HRESULT = transmute(named(s!("MFStartup"))?);
        let make: unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT =
            transmute(named(s!("MFCreateAttributes"))?);
        start(MF_VERSION, MFSTARTUP_FULL).ok().ok()?;
        let mut settings = std::ptr::null_mut();
        make(&mut settings, 2).ok().ok()?;
        (!settings.is_null()).then(|| IMFAttributes::from_raw(settings))
    }
}
