//! AVFoundation.
#![expect(unsafe_code, reason = "the player of the system has no safe name")]

use super::{Act, Frame, Now};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread as _, MainThreadMarker};
use objc2_av_foundation::*;
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_core_media::{CMTime, kCMTimeZero};
use objc2_core_video::{
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::cell::Cell;
use std::path::Path;

const CANNOT: &str = "This Mac cannot play this kind of file.";

pub struct Player {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    /// The first frame was looked at.
    straight: Cell<bool>,
}

impl Player {
    /// Reads nothing yet, and works only on the window's thread, as the system wants.
    pub fn open(file: &Path) -> Result<Self, String> {
        let thread = MainThreadMarker::new().ok_or("Only the window can play a file.")?;
        let url = NSURL::from_file_path(file).ok_or(CANNOT)?;
        // SAFETY: on the window's thread, and what is in the settings has the types that Apple's pages name.
        unsafe {
            let settings = settings().ok_or(CANNOT)?;
            let output =
                AVPlayerItemVideoOutput::initWithOutputSettings(AVPlayerItemVideoOutput::alloc(), Some(&settings));
            let item = AVPlayerItem::playerItemWithURL(&url, thread);
            item.addOutput(&output);
            let player = AVPlayer::playerWithPlayerItem(Some(&item), thread);
            Ok(Self { player, item, output, straight: Cell::new(false) })
        }
    }

    pub fn act(&self, act: Act) {
        // SAFETY: on the window's thread, because the player cannot leave it.
        unsafe {
            match act {
                Act::Play => self.player.play(),
                Act::Pause => self.player.pause(),
                Act::Jump(to) => {
                    let to = CMTime::with_seconds(to, 600);
                    self.player.seekToTime_toleranceBefore_toleranceAfter(to, kCMTimeZero, kCMTimeZero);
                }
                Act::Mute(on) => self.player.setMuted(on),
            }
        }
    }

    /// None while the file opens.
    pub fn look(&self) -> Result<Option<Now>, String> {
        // SAFETY: on the window's thread, because the player cannot leave it.
        unsafe {
            match self.item.status() {
                AVPlayerItemStatus::ReadyToPlay => {}
                AVPlayerItemStatus::Failed => {
                    let why = self.item.error().and_then(|error| error.localizedFailureReason());
                    return Err(why.map_or(CANNOT.into(), |why| why.to_string()));
                }
                _ => return Ok(None),
            }
            let (now, whole) = (self.item.currentTime(), self.item.duration().seconds());
            let (at, whole) = (now.seconds(), if whole.is_finite() { whole } else { 0. });
            let size = self.item.presentationSize();
            Ok(Some(Now {
                at,
                whole,
                ended: self.player.rate() == 0. && at >= whole - 0.05,
                size: (size.width > 0. && size.height > 0.).then_some((size.width as f32, size.height as f32)),
                frame: self.frame(now, size),
            }))
        }
    }

    /// # Safety
    /// Only on the window's thread.
    unsafe fn frame(&self, now: CMTime, size: CGSize) -> Option<Frame> {
        // SAFETY: as above. The second time may be null.
        unsafe {
            if !self.output.hasNewPixelBufferForItemTime(now) {
                return None;
            }
            let frame: Frame =
                self.output.copyPixelBufferForItemTime_itemTimeForDisplay(now, std::ptr::null_mut())?.into();
            if !self.straight.replace(true) {
                let is = (CVPixelBufferGetWidth(&frame) as f64, CVPixelBufferGetHeight(&frame) as f64);
                if self.turned() || is != (size.width, size.height) {
                    self.straighten();
                    return None;
                }
            }
            Some(frame)
        }
    }

    /// A phone writes how it was held beside the frames, and the frames as they come from its camera.
    ///
    /// # Safety
    /// Only on the window's thread.
    unsafe fn turned(&self) -> bool {
        const NOT: CGAffineTransform = CGAffineTransform { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
        // SAFETY: as above.
        unsafe {
            let mut tracks = self.item.tracks().into_iter().filter_map(|track| track.assetTrack());
            tracks.any(|track| track.preferredTransform() != NOT)
        }
    }

    /// The system then gives the frames turned, and with square pixels.
    ///
    /// # Safety
    /// Only on the window's thread.
    unsafe fn straighten(&self) {
        // SAFETY: as above.
        unsafe {
            #[expect(deprecated, reason = "the file is open, so there is nothing to wait for")]
            let composition = AVVideoComposition::videoCompositionWithPropertiesOfAsset(&self.item.asset());
            self.item.setVideoComposition(Some(&composition));
        }
    }
}

/// The window takes only this form of a frame, and reads its colors as BT.601. The system converts all others, also HDR.
fn settings() -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
    let form = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    // SAFETY: names that the system never changes.
    unsafe {
        let colors = NSDictionary::from_slices(
            &[AVVideoColorPrimariesKey?, AVVideoTransferFunctionKey?, AVVideoYCbCrMatrixKey?],
            &[
                AVVideoColorPrimaries_ITU_R_709_2?,
                AVVideoTransferFunction_ITU_R_709_2?,
                AVVideoYCbCrMatrix_ITU_R_601_4?,
            ],
        );
        let of_buffer = |name: &'static objc2_core_foundation::CFString| -> &'static NSString { name.as_ref() };
        Some(NSDictionary::from_slices(
            &[
                of_buffer(kCVPixelBufferPixelFormatTypeKey),
                of_buffer(kCVPixelBufferMetalCompatibilityKey),
                AVVideoColorPropertiesKey?,
            ],
            &[form.as_ref(), NSNumber::new_bool(true).as_ref(), colors.as_ref()],
        ))
    }
}
