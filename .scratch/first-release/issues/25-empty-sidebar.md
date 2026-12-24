# 25: The sidebar can stay empty after launch

**What to build:** The sidebar lists the sessions as soon as they are read, wherever the pointer is.

**Blocked by:** None (can start immediately)

**Status:** claimed. The code is written and was not run yet

- [ ] With the pointer resting on the sidebar when the app starts, the sessions appear
- [ ] On Wayland they appear before the mouse has moved
- [ ] Rows still keep their places while the pointer is over a filled sidebar

## Facts

- `Sidebar::show` in `crates/desktop/src/ui/sidebar.rs` does not arrange its rows while `pointed` is set. The first list then never gets in, and only the board fills.
- Seen on X11 with the pointer on the sidebar at launch. The sessions appeared when the pointer left. The code is the same on every system.
- On Wayland the sidebar was empty at every launch, until a key was pressed. GPUI gives the top left corner as the pointer's place until the mouse enters the window, and that lies in the sidebar.
- The first half was corrected in 7b8ecb5: rows are arranged while there are none.
- The second half remained. The engine knows which sessions are open only a moment after its first answer. Until then every session counts as finished, so the first rows were projects alone, and those were kept. Now the rows are arranged when none of them is known to be open and a session is.
- What opens after that still waits until the pointer has left, as on a filled sidebar. On Wayland that is when the mouse first moves in the window. During the very first import, some sessions can come in that way.
