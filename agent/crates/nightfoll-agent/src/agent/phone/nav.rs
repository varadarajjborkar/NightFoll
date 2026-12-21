//! The bottom navigation bar of a phone app: "open Shorts" (the YouTube app, then its Shorts
//! tab) and "the second option at the bottom". The bar is read from the accessibility tree, the
//! tab is tapped by ref and the tree is read again to check it is the selected one.

use super::tap::Press;
use super::*;
use nf_screen::{BottomItem, NavPick};

impl Agent {
    /// Tap the bar item `r#ref` ("Shorts") and say whether it is selected afterwards.
    #[allow(clippy::too_many_arguments)]
    async fn tap_tab(
        &self,
        label: &str,
        r#ref: &str,
        els: &[nf_screen::Element],
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        let click = ToolCall::new("ui_click", json!({ "ref": r#ref }));
        match self
            .phone_press(click, &tr.text, trace, cancel, rep, started)
            .await
        {
            Press::Done => {}
            Press::Not(m) => return m,
        }
        self.note_chosen(els, r#ref, None);
        // read the bar again: the tab must be the selected one now
        let seen = self.phone_seen(trace, cancel).await;
        let selected = seen.is_some_and(|s| {
            matches!(
                nf_screen::bottom_tab(label, &s.els, s.screen),
                NavPick::Item { selected: true, .. }
            )
        });
        if selected {
            format!("Opened the {label} tab.")
        } else {
            format!("Tapped {label}, but I cannot confirm from the screen that it is selected.")
        }
    }

    /// The step of "open Shorts" after the app is open: the tab by name.
    pub(super) async fn phone_open_tab(
        &self,
        name: &str,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        // the app may still be drawing its first screen: look up to twice
        for attempt in 0..2 {
            self.phone.forget_tree();
            let Some(seen) = self.phone_seen(trace, cancel).await else {
                return format!("I could not read the screen to find the {name} tab.");
            };
            match nf_screen::bottom_tab(name, &seen.els, seen.screen) {
                NavPick::Item { selected: true, .. } => {
                    return format!("The {name} tab is already open.");
                }
                NavPick::Item { r#ref, label, .. } => {
                    return self
                        .tap_tab(&label, &r#ref, &seen.els, tr, trace, cancel, rep, started)
                        .await;
                }
                _ if attempt == 0 && !cancel.is_cancelled() => continue,
                _ => {}
            }
        }
        format!("I could not find the {name} tab on this screen, so I left it.")
    }

    /// "The second option at the bottom": the Nth item of the bottom bar.
    pub(super) async fn phone_bottom_item(
        &self,
        item: &BottomItem,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        rep.rules.push("phone.bottom_item".into());
        let Some(seen) = self.phone_seen(trace, cancel).await else {
            rep.route = Route::Reply;
            rep.message = "I could not read the screen, so I did not tap anything.".into();
            rep.reply = Some(rep.message.clone());
            return;
        };
        match nf_screen::pick_bottom(item, &seen.els, seen.screen) {
            NavPick::Item {
                selected: true,
                label,
                ..
            } => {
                rep.route = Route::Fast;
                rep.message = format!("{label} is already selected.");
            }
            NavPick::Item { r#ref, label, .. } => {
                rep.route = Route::Fast;
                let m = self
                    .tap_tab(&label, &r#ref, &seen.els, tr, trace, cancel, rep, started)
                    .await;
                if rep.route == Route::Fast || rep.route == Route::Skill {
                    rep.message = m;
                }
            }
            NavPick::Ask(labels) => {
                let names: Vec<String> = labels.iter().map(|(_, l)| l.clone()).collect();
                let items = names
                    .iter()
                    .map(|l| nf_context::entities::Item {
                        label: l.clone(),
                        r#ref: None,
                    })
                    .collect();
                self.ents
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_list(unix_now(), self.px.epoch(), items);
                rep.route = Route::Reply;
                rep.message = format!(
                    "I see {} items at the bottom: {}. Which one?",
                    names.len(),
                    names.join(", ")
                );
                rep.reply = Some(rep.message.clone());
            }
            NavPick::NoBar => {
                rep.route = Route::Reply;
                rep.message =
                    "I cannot see a bar of options at the bottom of this screen, so I did not tap anything."
                        .into();
                rep.reply = Some(rep.message.clone());
            }
        }
    }
}
