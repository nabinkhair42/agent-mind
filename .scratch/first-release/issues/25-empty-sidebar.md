# 25: The sidebar can stay empty after launch

**What to build:** The sidebar lists the sessions as soon as they are read, wherever the pointer is.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] With the pointer resting on the sidebar when the app starts, the sessions appear
- [ ] On Wayland they appear before the mouse has moved
- [ ] Rows still keep their places while the pointer is over a filled sidebar

## Facts

- `Sidebar::show` in `crates/desktop/src/ui/sidebar.rs` does not arrange its rows while `pointed` is set. The first list then never gets in, and only the board fills.
- Seen on X11 with the pointer on the sidebar at launch. The sessions appeared when the pointer left. The code is the same on every system.
- On Wayland the sidebar was empty at every launch, until a key was pressed. GPUI gives the top left corner as the pointer's place until the mouse enters the window, and that lies in the sidebar.
- A likely fix is to arrange the rows also when there are none yet. It has not been tried.
