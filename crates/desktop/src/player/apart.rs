//! Keeps a player of the system on a thread of its own, because opening, jumping and closing can wait, and so can each
//! frame on its way out of the system.

use super::system::System;
use super::{Act, Now};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const PACE: Duration = Duration::from_millis(8);
/// A jump without playing brings one more frame, which takes the system a moment.
const SETTLED: Duration = Duration::from_secs(2);

type Told = Result<Option<Now>, String>;

/// Without it the thread ends, and closes the file.
pub struct Player {
    tell: Sender<Act>,
    told: Arc<Mutex<Told>>,
}

impl Player {
    pub fn open(file: &Path) -> Result<Self, String> {
        let (tell, acts) = channel();
        let told = Arc::new(Mutex::new(Ok(None)));
        let (file, tells) = (file.to_path_buf(), told.clone());
        std::thread::spawn(move || {
            let say = |now: Told| *tells.lock().unwrap_or_else(PoisonError::into_inner) = now;
            let system = match System::open(&file) {
                Ok(system) => system,
                Err(why) => return say(Err(why)),
            };
            let (mut playing, mut acted) = (false, Instant::now());
            loop {
                let opening = {
                    let mut now = system.look();
                    let mut before = tells.lock().unwrap_or_else(PoisonError::into_inner);
                    if let (Ok(Some(now)), Ok(Some(before))) = (&mut now, &mut *before) {
                        // The window did not take it yet.
                        now.frame = now.frame.take().or(before.frame.take());
                    }
                    *before = now;
                    match &*before {
                        Err(_) => return,
                        Ok(now) => now.is_none(),
                    }
                };
                let rests = !playing && !opening && acted.elapsed() > SETTLED;
                let act = if rests {
                    acts.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    acts.recv_timeout(PACE)
                };
                match act {
                    Ok(act) => {
                        match act {
                            Act::Play => playing = true,
                            Act::Pause => playing = false,
                            _ => {}
                        }
                        acted = Instant::now();
                        system.act(act);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Ok(Self { tell, told })
    }

    pub fn act(&self, act: Act) {
        // The thread is gone only when the file cannot play, which `look` says.
        let _ = self.tell.send(act);
    }

    /// None while the file opens.
    pub fn look(&self) -> Told {
        match &mut *self.told.lock().unwrap_or_else(PoisonError::into_inner) {
            Ok(now) => Ok(now.as_mut().map(|now| Now { frame: now.frame.take(), ..*now })),
            Err(why) => Err(why.clone()),
        }
    }
}
