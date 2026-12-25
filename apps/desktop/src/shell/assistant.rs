//! What one sees of an assistant: the window to connect it, the question
//! whether it may edit, and a card with what it did.

use gpui::{AnyElement, ClipboardItem, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::Shell;
use crate::assets::Icon;
use crate::assistant::{Link, connect};
use crate::components::{Button, ButtonSize, ButtonVariant, dialog, icon_view, one_line, switch_row};
use crate::theme::ActiveTheme;

const PRIVACY: &str = "Your videos and sound stay on this computer. File names, clip times and caption text \
                       go to the company that runs your assistant.";

/// What a button does with the helper's place; gives what to say.
type Give = fn(&std::path::Path, &mut Context<Shell>) -> Result<String, String>;

fn copy(text: String, cx: &mut Context<Shell>) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

const CLAUDE_DESKTOP: (&str, &str, &str, Give) = (
    "Claude Desktop",
    "Opens a package there. Review it and press Install.",
    "Open",
    |helper, cx| {
        let path = connect::save_package(helper)?;
        cx.open_with_system(&path);
        Ok("Saved Gume.mcpb in Downloads. Go on in Claude".into())
    },
);

const OTHERS: [(&str, &str, &str, Give); 4] = [
    ("Claude Code", "Paste the line in the terminal.", "Copy the line", |helper, cx| {
        copy(connect::claude_code(&connect::command(helper)), cx);
        Ok("Copied. Paste it in the terminal".into())
    }),
    ("ChatGPT and others", "Add an MCP server of the kind STDIO there, and paste.", "Copy the command", |helper, cx| {
        copy(connect::command(helper), cx);
        Ok("Copied. Paste it as the command of a new MCP server".into())
    }),
    ("VS Code", "Opens its own install page.", "Open", |helper, cx| {
        cx.open_url(&connect::vs_code(&connect::command(helper)));
        Ok("Go on in VS Code".into())
    }),
    ("LM Studio", "Opens its own install page.", "Open", |helper, cx| {
        cx.open_url(&connect::lm_studio(&connect::command(helper)));
        Ok("Go on in LM Studio".into())
    }),
];

impl Shell {
    fn say(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.with_project(cx, |project, cx| {
            project.status = Some(text);
            cx.notify();
        });
    }

    pub(super) fn assistant_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *window.theme();
        let colors = theme.colors;
        let link = self.link.read(cx);
        let (on, trouble, connected) = (link.is_on(), link.trouble.clone(), link.connected.clone());
        let refused = link.refused().len();
        let helper = connect::helper();
        let small = |text: SharedString| div().text_xs().text_color(colors.muted_foreground).child(text);
        let turned = self.link.clone();
        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(small("Ask an assistant on this computer to cut pauses, caption, reframe and export for you.".into()))
            .child(switch_row("assistant-on", "Let an assistant edit in this window", on, window, move |on, _, cx| {
                turned.update(cx, |link, cx| link.turn(on, cx))
            }))
            .children(trouble.map(|why| div().text_xs().text_color(colors.destructive).child(why)));
        if on {
            content = match helper {
                Err(why) => content.child(div().text_xs().text_color(colors.destructive).child(why)),
                Ok(helper) => {
                    let first = cfg!(any(windows, target_os = "macos")).then_some(CLAUDE_DESKTOP);
                    let rows = first.into_iter().chain(OTHERS).map(|(name, about, label, give)| {
                        let helper = helper.clone();
                        let button = Button::new(name, label).size(ButtonSize::Small).variant(ButtonVariant::Secondary);
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .p_2()
                            .rounded(theme.radius)
                            .bg(colors.card)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(name))
                                    .child(small(about.into())),
                            )
                            .child(button.on_click(cx.listener(move |this, _, _, cx| {
                                let (Ok(said) | Err(said)) = give(&helper, cx);
                                this.say(said, cx);
                            })))
                    });
                    let rows: Vec<_> = rows.collect();
                    content.children(rows).child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                small("Recipes teach an assistant whole jobs, like an upright video with captions.".into())
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                Button::new("save-recipes", "Save the recipes")
                                    .size(ButtonSize::Small)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| match connect::save_recipes() {
                                        Ok(path) => {
                                            cx.reveal_path(&path);
                                            this.say("Saved two recipes in Downloads", cx);
                                        }
                                        Err(why) => this.say(why, cx),
                                    })),
                            ),
                    )
                }
            };
            let status = match connected {
                Some(name) => format!("Connected: {name}"),
                None => "Waiting for the assistant…".into(),
            };
            content = content.child(div().text_sm().font_weight(FontWeight::MEDIUM).child(status));
            if refused > 0 {
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(small("You didn't allow an assistant that asked.".into()).flex_1().min_w_0())
                        .child(
                            Button::new("assistant-ask-again", "Ask me again")
                                .size(ButtonSize::Small)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.with_link(cx, |link, cx| link.forget_refused(cx))
                                })),
                        ),
                );
            }
        }
        content = content.child(small(PRIVACY.into()));
        let shell = cx.entity();
        dialog("assistant-backdrop", 520., 0., "Connect an assistant", content, window, move |_, cx| {
            shell.update(cx, |this, cx| {
                this.assistant_open = false;
                cx.notify();
            })
        })
    }

    /// "May it edit?", while a call waits for the answer.
    pub(super) fn assistant_question(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let client = self.link.read(cx).asking.clone()?;
        let says = if client.is_empty() { "It didn't say its name.".into() } else { {
            // Its name can't end the quotes and go on in our words.
            format!("It says it is “{}”.", client.replace(['“', '”', '„', '‟', '"', '«', '»'], "'"))
        } };
        let muted = window.theme().colors.muted_foreground;
        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_sm().child(says))
            .child(div().text_xs().text_color(muted).child(PRIVACY))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("assistant-no", "Don't allow")
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.with_link(cx, |link, cx| link.allow(false, cx)))),
                    )
                    .child(
                        Button::new("assistant-yes", "Allow until I close Gume")
                            .on_click(cx.listener(|this, _, _, cx| this.with_link(cx, |link, cx| link.allow(true, cx)))),
                    ),
            );
        let link = self.link.clone();
        let title = "An assistant wants to edit this project";
        Some(dialog("assistant-question", 440., 0., title, content, window, move |_, cx| {
            // A click beside it, or Escape, is no yes.
            link.update(cx, |link, cx| link.allow(false, cx))
        }))
    }

    pub(super) fn with_link(&self, cx: &mut Context<Self>, action: impl FnOnce(&mut Link, &mut Context<Link>)) {
        self.link.update(cx, action);
    }

    /// The latest request, with Stop and Undo, in a corner of the window.
    pub(super) fn assistant_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = window.theme().colors;
        let link = self.link.read(cx);
        let card = link.card.clone()?;
        let (stopped, can_undo) = (link.stopped, link.can_undo(self.project.read(cx)));
        let small = |id: &'static str, label: &'static str| {
            Button::new(id, label).size(ButtonSize::Small).variant(ButtonVariant::Secondary)
        };
        let said = if stopped { "Stopped. It can't edit until you let it go on".into() } else { card.said.clone() };
        Some(
            div()
                .absolute()
                .bottom(px(18.))
                .right(px(18.))
                .occlude()
                .w(px(300.))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(10.))
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .shadow_lg()
                .text_xs()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon_view(Icon::Bot, 15., colors.muted_foreground))
                        .child(one_line(card.client.clone()).flex_1().text_sm().font_weight(FontWeight::SEMIBOLD))
                        // Stopped, this is the only place to let it go on.
                        .when(!stopped, |row| {
                            row.child(
                                Button::icon("assistant-hide", Icon::X, "Hide").size(ButtonSize::IconSmall).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.with_link(cx, |link, cx| {
                                            link.card = None;
                                            cx.notify();
                                        })
                                    }),
                                ),
                            )
                        }),
                )
                .child(one_line(format!("“{}”", card.request)).text_color(colors.muted_foreground))
                .child(div().child(said))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(if stopped {
                            small("assistant-go", "Let it go on")
                                .on_click(cx.listener(|this, _, _, cx| this.with_link(cx, |link, cx| link.go_on(cx))))
                        } else {
                            small("assistant-stop", "Stop")
                                .on_click(cx.listener(|this, _, _, cx| this.with_link(cx, |link, cx| link.stop(cx))))
                        })
                        .child(
                            small("assistant-undo", "Undo")
                                .disabled(!can_undo)
                                .tooltip("Takes back the whole request. Exported files stay")
                                .on_click(cx.listener(|this, _, _, cx| this.with_link(cx, |link, cx| link.undo(cx)))),
                        ),
                )
                .into_any_element(),
        )
    }
}
