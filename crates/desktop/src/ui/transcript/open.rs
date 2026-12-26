//! Opens and closes the work of a turn, its steps and long messages.

use super::rows::{Row, Shown, What};
use super::rows::{opened, printed, said, under};
use super::{NOW, Transcript};
use crate::ui::Backend;
use crate::ui::live::Following;
use agentmind_desktop::app::Steps;
use gpui_kit::*;
use std::rc::Rc;

impl Transcript {
    pub fn fold_live(&mut self, cx: &mut Context<Self>) {
        self.live.iter_mut().for_each(Following::fold);
        self.settle(cx);
        cx.notify();
    }

    /// Shows the live part in the last row, or takes it away.
    pub(super) fn settle(&mut self, cx: &mut Context<Self>) {
        let wants = !self.newer
            && matches!(self.answer, Some(Ok(())))
            && self.live.as_ref().is_some_and(|live| live.there(&said(&self.rows)));
        if std::mem::replace(&mut self.lives, wants) || wants {
            let end = self.rows.len();
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(end..end + 1, cx));
        }
    }

    /// Opens or closes one of the rows before a message.
    pub(super) fn unfold(&mut self, key: i64, n: usize, cx: &mut Context<Self>) {
        if key == NOW {
            if let Some((step, depth)) = self.live.as_mut().and_then(|live| live.unfold_step(n)) {
                self.look_up(key, n, printed(key, n, depth, step), cx);
            }
            self.settle(cx);
            return cx.notify();
        }
        let Some(ix) =
            self.rows.iter().position(|row| row.key == key && row.done.as_ref().is_some_and(|done| done.n == n))
        else {
            return;
        };
        let end = under(&self.rows, ix);
        let mut inner = Vec::new();
        if let Some(done) = &mut Rc::make_mut(&mut self.rows)[ix].done {
            let open = !done.open.unwrap_or_default();
            done.open = Some(open);
            if open {
                inner = done.inner.clone();
            }
            if open && inner.is_empty() {
                match &done.what {
                    What::Step(Shown { opens: Some(step), .. }) => {
                        let read = printed(key, n, done.depth, step.clone());
                        self.look_up(key, n, read, cx);
                    }
                    what => {
                        let thought = matches!(what, What::Line { thought: true, .. });
                        self.look_up(
                            key,
                            n,
                            move |backend, _| {
                                opened(
                                    key,
                                    thought,
                                    backend.steps(key).unwrap_or_else(|e| Steps { steps: Vec::new(), note: Some(e) }),
                                )
                            },
                            cx,
                        );
                    }
                }
            }
        }
        self.replace(ix, ix + 1..end, inner, cx);
    }

    /// Opens or closes a message of another agent.
    pub(super) fn unfold_message(&mut self, key: i64, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&key) {
            self.unfolded.insert(key);
        }
        if let Some(ix) = self.rows.iter().rposition(|row| row.key == key) {
            self.replace(ix, ix + 1..ix + 1, Vec::new(), cx);
        }
    }

    /// Reads what stands below a row that was just opened: what the agent did before a message, or what came back from a step.
    fn look_up(
        &mut self,
        key: i64,
        n: usize,
        read: impl FnOnce(&Backend, &str) -> Vec<Row> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let owner = session.clone();
            let inner = cx.background_spawn(async move { read(&backend, &owner) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.session != Some(session) {
                    return;
                }
                if key == NOW {
                    this.live.iter_mut().for_each(|live| live.printed(n, inner.clone()));
                    this.settle(cx);
                    return cx.notify();
                }
                // It may be closed again.
                let waits = |row: &Row| {
                    row.key == key
                        && row
                            .done
                            .as_ref()
                            .is_some_and(|done| done.n == n && done.open == Some(true) && done.inner.is_empty())
                };
                let Some(ix) = this.rows.iter().position(waits) else { return };
                let Some(done) = &mut Rc::make_mut(&mut this.rows)[ix].done else { return };
                done.inner = inner.clone();
                this.replace(ix, ix + 1..ix + 1, inner, cx);
            });
        })
        .detach();
    }
}
