//! The accounts section of the Runtimes pane: who may sign in to a runtime and what each role may
//! do. It edits nothing locally: every change is sent to the runtime, which checks it, and the
//! list is read again afterwards.

use std::collections::BTreeSet;

use eframe::egui::{self, Ui};
use runtime_client::AccountsAnswer;

/// What the user asked for in a frame.
pub enum Action {
    /// Make an account.
    Add {
        /// The account name.
        name: String,
        /// Its first password.
        password: String,
        /// Its role.
        role: String,
    },
    /// Remove an account.
    Remove(String),
    /// Give another account a new password.
    Reset {
        /// The account.
        name: String,
        /// The new password.
        password: String,
    },
    /// Change the password of the account that is signed in.
    ChangeOwn {
        /// The password now.
        current: String,
        /// The new one.
        new: String,
    },
    /// Define a role, or replace its permissions.
    DefineRole {
        /// The role name.
        name: String,
        /// What the role may do.
        permissions: BTreeSet<String>,
    },
    /// Read the accounts again.
    Refresh,
}

/// The accounts the runtime reported, and the forms being filled in.
#[derive(Default)]
pub struct AccountsEditor {
    answer: Option<AccountsAnswer>,
    new_name: String,
    new_password: String,
    new_role: String,
    /// The account whose password is being reset.
    reset_for: Option<String>,
    reset_password: String,
    /// The account the user is asked to confirm the removal of.
    confirm_remove: Option<String>,
    current: String,
    own_new: String,
    role_name: String,
    role_permissions: BTreeSet<String>,
}

impl AccountsEditor {
    /// Takes what the runtime reported. The forms stay as they are, except the passwords, which
    /// are cleared so they do not stay in memory longer than needed.
    pub fn load(&mut self, answer: AccountsAnswer) {
        self.new_password.clear();
        self.reset_password.clear();
        self.current.clear();
        self.own_new.clear();
        if self.new_role.is_empty() || !answer.roles.contains_key(&self.new_role) {
            self.new_role = answer.roles.keys().next().cloned().unwrap_or_default();
        }
        if self
            .reset_for
            .as_ref()
            .is_some_and(|name| !answer.accounts.contains_key(name))
        {
            self.reset_for = None;
        }
        self.confirm_remove = None;
        self.answer = Some(answer);
    }

    /// Whether the accounts were read.
    #[must_use]
    pub const fn is_loaded(&self) -> bool {
        self.answer.is_some()
    }

    /// The accounts as the runtime reported them.
    #[must_use]
    pub const fn answer(&self) -> Option<&AccountsAnswer> {
        self.answer.as_ref()
    }

    /// Forgets everything, for another runtime or another sign-in.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Draws the section. `busy` is whether a call is under way; no change starts then.
    pub fn show(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let answer = self.answer.clone()?;
        let mut action = None;
        if ui
            .add_enabled(!busy, egui::Button::new("Read the accounts again"))
            .clicked()
        {
            action = Some(Action::Refresh);
        }

        ui.strong("Who may sign in");
        egui::Grid::new("accounts-list")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for (name, role) in &answer.accounts {
                    ui.label(name);
                    ui.label(role);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new("Reset password"))
                            .on_hover_text(format!("Give {name} a new password"))
                            .clicked()
                        {
                            self.reset_for = Some(name.clone());
                            self.reset_password.clear();
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new("Remove"))
                            .on_hover_text(format!("Remove the account {name}"))
                            .clicked()
                        {
                            self.confirm_remove = Some(name.clone());
                        }
                    });
                    ui.end_row();
                }
            });
        if let Some(name) = self.reset_for.clone() {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(format!("New password for {name}")).id;
                ui.add(
                    egui::TextEdit::singleline(&mut self.reset_password)
                        .password(true)
                        .desired_width(160.0),
                )
                .labelled_by(label);
                let ready = !busy && !self.reset_password.is_empty();
                if ui
                    .add_enabled(ready, egui::Button::new("Set the password"))
                    .clicked()
                {
                    action = Some(Action::Reset {
                        name: name.clone(),
                        password: std::mem::take(&mut self.reset_password),
                    });
                    self.reset_for = None;
                }
                if ui.button("Cancel").clicked() {
                    self.reset_for = None;
                    self.reset_password.clear();
                }
            });
        }
        if let Some(name) = self.confirm_remove.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(0xe0, 0xc0, 0x60),
                    format!(
                        "Remove the account {name}? It is signed out and cannot sign in again."
                    ),
                );
                if ui
                    .add_enabled(!busy, egui::Button::new("Yes, remove it"))
                    .clicked()
                {
                    action = Some(Action::Remove(name));
                    self.confirm_remove = None;
                }
                if ui.button("Keep it").clicked() {
                    self.confirm_remove = None;
                }
            });
        }

        ui.separator();
        ui.strong("New account");
        ui.horizontal_wrapped(|ui| {
            let name = ui.label("New account name").id;
            ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(120.0))
                .labelled_by(name);
            let password = ui.label("First password").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.new_password)
                    .password(true)
                    .desired_width(120.0),
            )
            .labelled_by(password);
            let role_label = ui.label("Role of the new account").id;
            egui::ComboBox::from_id_salt("new-account-role")
                .selected_text(&self.new_role)
                .show_ui(ui, |ui| {
                    for role in answer.roles.keys() {
                        ui.selectable_value(&mut self.new_role, role.clone(), role);
                    }
                })
                .response
                .labelled_by(role_label);
            let ready = !busy && !self.new_name.trim().is_empty() && !self.new_password.is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Add account"))
                .clicked()
            {
                action = Some(Action::Add {
                    name: self.new_name.trim().to_owned(),
                    password: std::mem::take(&mut self.new_password),
                    role: self.new_role.clone(),
                });
                self.new_name.clear();
            }
        });

        ui.separator();
        ui.strong("Roles");
        let every: BTreeSet<String> = answer.roles.values().flatten().cloned().collect();
        for (role, permissions) in &answer.roles {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{role}: {}",
                    permissions
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if ui
                    .small_button("Edit")
                    .on_hover_text(format!("Change what {role} may do"))
                    .clicked()
                {
                    self.role_name.clone_from(role);
                    self.role_permissions.clone_from(permissions);
                }
            });
        }
        ui.horizontal(|ui| {
            let label = ui.label("Role name").id;
            ui.add(egui::TextEdit::singleline(&mut self.role_name).desired_width(120.0))
                .labelled_by(label);
        });
        ui.horizontal_wrapped(|ui| {
            for permission in &every {
                let mut on = self.role_permissions.contains(permission);
                if ui.checkbox(&mut on, permission).changed() {
                    if on {
                        self.role_permissions.insert(permission.clone());
                    } else {
                        self.role_permissions.remove(permission);
                    }
                }
            }
        });
        if ui
            .add_enabled(
                !busy && !self.role_name.trim().is_empty(),
                egui::Button::new("Save the role"),
            )
            .clicked()
        {
            action = Some(Action::DefineRole {
                name: self.role_name.trim().to_owned(),
                permissions: self.role_permissions.clone(),
            });
        }

        ui.separator();
        ui.strong("My password");
        ui.horizontal_wrapped(|ui| {
            let current = ui.label("Current password").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.current)
                    .password(true)
                    .desired_width(120.0),
            )
            .labelled_by(current);
            let new = ui.label("New password").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.own_new)
                    .password(true)
                    .desired_width(120.0),
            )
            .labelled_by(new);
            let ready = !busy && !self.current.is_empty() && !self.own_new.is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Change my password"))
                .clicked()
            {
                action = Some(Action::ChangeOwn {
                    current: std::mem::take(&mut self.current),
                    new: std::mem::take(&mut self.own_new),
                });
            }
        });
        action
    }
}
