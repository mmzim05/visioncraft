//! Accounts, roles and access tokens, held by the runtime itself.
//!
//! Roles are whatever the user makes of them: a name and a set of permissions, with no built-in
//! defaults. The first account gets the built-in administrator role, which has every
//! permission, so the runtime can never lock everyone out. Until the first account exists,
//! everything is denied. Passwords are hashed with Argon2.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use serde::{Deserialize, Serialize};

/// A thing a role may be allowed to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// See the state, the active program and the version.
    ViewStatus,
    /// Read tag values.
    ReadTags,
    /// Write tag values.
    WriteTags,
    /// Run a scan by hand.
    ManualTrigger,
    /// Activate the runtime.
    Activate,
    /// Deactivate the runtime.
    Deactivate,
    /// Upload a program and make it the active one.
    Deploy,
    /// Go back to an earlier program.
    Rollback,
    /// Override warnings of the pre-deploy review.
    OverrideWarnings,
    /// Debug a running program.
    Debug,
    /// See the live image and overlays.
    ViewImages,
    /// Create and change accounts, roles and tokens.
    ManageAccounts,
    /// Upgrade the runtime program.
    UpdateRuntime,
    /// Change the cameras and protocol links, and see their settings.
    ManageDevices,
}

impl Permission {
    /// Every permission.
    pub const ALL: [Self; 14] = [
        Self::ViewStatus,
        Self::ReadTags,
        Self::WriteTags,
        Self::ManualTrigger,
        Self::Activate,
        Self::Deactivate,
        Self::Deploy,
        Self::Rollback,
        Self::OverrideWarnings,
        Self::Debug,
        Self::ViewImages,
        Self::ManageAccounts,
        Self::UpdateRuntime,
        Self::ManageDevices,
    ];
}

/// The role the first account gets. It has every permission and cannot be changed.
pub const ADMIN_ROLE: &str = "administrator";

/// Why an account operation failed.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    /// The accounts file could not be read or written.
    #[error("accounts file: {0}")]
    Io(String),
    /// The first account already exists.
    #[error("the first account already exists")]
    AlreadySetUp,
    /// The name or the password is empty or unusable.
    #[error("{0}")]
    Invalid(String),
    /// An account, role or token does not exist.
    #[error("{0} does not exist")]
    Unknown(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Account {
    /// The password as a PHC string (Argon2id, with its own salt).
    password: String,
    role: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    roles: BTreeMap<String, BTreeSet<Permission>>,
    accounts: BTreeMap<String, Account>,
    /// Access tokens by the SHA-256 of the token: the token itself is shown once and not kept.
    tokens: BTreeMap<String, String>,
    /// For a tag path: the roles that may write it. A tag with no entry may be written by every
    /// role that may write tags at all. Kept by name, so the program stays portable.
    #[serde(default)]
    tag_write_roles: BTreeMap<String, BTreeSet<String>>,
}

/// The accounts of a runtime, kept in a file.
pub struct Accounts {
    path: PathBuf,
    data: Data,
    /// A password hash of a password nobody has, checked when a name is unknown so that a wrong
    /// name and a wrong password take about the same time.
    decoy: String,
}

impl Accounts {
    /// Opens the accounts file, or starts with none when it does not exist.
    ///
    /// # Errors
    ///
    /// [`AccountError::Io`] when the file exists and cannot be read.
    pub fn open(path: &Path) -> Result<Self, AccountError> {
        let data = match fs::read_to_string(path) {
            Ok(text) => {
                serde_json::from_str(&text).map_err(|error| AccountError::Io(error.to_string()))?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(error) => return Err(AccountError::Io(error.to_string())),
        };
        Ok(Self {
            path: path.to_owned(),
            data,
            decoy: Self::hash(&crate::random_token())?,
        })
    }

    fn save(&self) -> Result<(), AccountError> {
        let text = serde_json::to_string_pretty(&self.data)
            .map_err(|error| AccountError::Io(error.to_string()))?;
        let temporary = self.path.with_extension("tmp");
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder).map_err(|error| AccountError::Io(error.to_string()))?;
        }
        fs::write(&temporary, text).map_err(|error| AccountError::Io(error.to_string()))?;
        fs::rename(&temporary, &self.path).map_err(|error| AccountError::Io(error.to_string()))
    }

    /// Whether there are no accounts yet. Until there is one, everything is denied.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.accounts.is_empty()
    }

    fn hash(password: &str) -> Result<String, AccountError> {
        if password.chars().count() < 8 {
            return Err(AccountError::Invalid(
                "the password needs at least 8 characters".to_owned(),
            ));
        }
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|error| AccountError::Invalid(error.to_string()))
    }

    /// Creates the first account, with the administrator role.
    ///
    /// # Errors
    ///
    /// [`AccountError::AlreadySetUp`] when an account exists, or [`AccountError::Invalid`] for an
    /// empty name or a password under 8 characters.
    pub fn create_first(&mut self, name: &str, password: &str) -> Result<(), AccountError> {
        if !self.is_empty() {
            return Err(AccountError::AlreadySetUp);
        }
        self.add_account(name, password, ADMIN_ROLE)
    }

    /// Adds an account with an existing role (the administrator role always exists once the first
    /// account is made).
    ///
    /// # Errors
    ///
    /// The name is empty or taken, the password is too short, or the role does not exist.
    pub fn add_account(
        &mut self,
        name: &str,
        password: &str,
        role: &str,
    ) -> Result<(), AccountError> {
        if name.trim().is_empty() {
            return Err(AccountError::Invalid("the name is empty".to_owned()));
        }
        if self.data.accounts.contains_key(name) {
            return Err(AccountError::Invalid(format!(
                "the account '{name}' exists"
            )));
        }
        if role == ADMIN_ROLE {
            self.data
                .roles
                .insert(ADMIN_ROLE.to_owned(), Permission::ALL.into_iter().collect());
        }
        if !self.data.roles.contains_key(role) {
            return Err(AccountError::Unknown(format!("the role '{role}'")));
        }
        let password = Self::hash(password)?;
        self.data.accounts.insert(
            name.to_owned(),
            Account {
                password,
                role: role.to_owned(),
            },
        );
        self.save()
    }

    /// The accounts with their roles, by name.
    #[must_use]
    pub fn account_roles(&self) -> BTreeMap<String, String> {
        self.data
            .accounts
            .iter()
            .map(|(name, account)| (name.clone(), account.role.clone()))
            .collect()
    }

    /// The roles with what each may do.
    #[must_use]
    pub fn roles(&self) -> BTreeMap<String, BTreeSet<Permission>> {
        self.data.roles.clone()
    }

    /// Gives an account a new password.
    ///
    /// # Errors
    ///
    /// The account does not exist, the password is under 8 characters, or the file cannot be
    /// written.
    pub fn set_password(&mut self, name: &str, password: &str) -> Result<(), AccountError> {
        let hashed = Self::hash(password)?;
        let account = self
            .data
            .accounts
            .get_mut(name)
            .ok_or_else(|| AccountError::Unknown(format!("the account '{name}'")))?;
        account.password = hashed;
        self.save()
    }

    /// Removes an account. The last administrator cannot be removed: nobody could manage the
    /// runtime after that.
    ///
    /// # Errors
    ///
    /// The account does not exist, it is the last administrator, or the file cannot be written.
    pub fn remove_account(&mut self, name: &str) -> Result<(), AccountError> {
        let role = self
            .data
            .accounts
            .get(name)
            .map(|account| account.role.clone())
            .ok_or_else(|| AccountError::Unknown(format!("the account '{name}'")))?;
        let administrators = self
            .data
            .accounts
            .values()
            .filter(|account| account.role == ADMIN_ROLE)
            .count();
        if role == ADMIN_ROLE && administrators <= 1 {
            return Err(AccountError::Invalid(
                "the last administrator cannot be removed".to_owned(),
            ));
        }
        self.data.accounts.remove(name);
        self.save()
    }

    /// Defines a role: a name and what it may do. The administrator role cannot be changed.
    ///
    /// # Errors
    ///
    /// The name is empty or is the administrator role.
    pub fn define_role(
        &mut self,
        name: &str,
        permissions: BTreeSet<Permission>,
    ) -> Result<(), AccountError> {
        if name.trim().is_empty() || name == ADMIN_ROLE {
            return Err(AccountError::Invalid(
                "the role name is empty or is the administrator".to_owned(),
            ));
        }
        self.data.roles.insert(name.to_owned(), permissions);
        self.save()
    }

    /// Which roles may write a tag, by tag path. A tag that is not listed is open to every role
    /// that has the permission to write tags.
    #[must_use]
    pub fn tag_write_roles(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.data.tag_write_roles.clone()
    }

    /// Replaces the per-tag write permissions. A tag with an empty set of roles can be written by
    /// nobody from the outside.
    ///
    /// # Errors
    ///
    /// A role named here does not exist, or the file cannot be written.
    pub fn set_tag_write_roles(
        &mut self,
        roles: BTreeMap<String, BTreeSet<String>>,
    ) -> Result<(), AccountError> {
        for role in roles.values().flatten() {
            if role != ADMIN_ROLE && !self.data.roles.contains_key(role) {
                return Err(AccountError::Unknown(format!("the role '{role}'")));
            }
        }
        self.data.tag_write_roles = roles;
        self.save()
    }

    /// Whether `role` may write the tag at `path`, given that it may write tags at all. The
    /// administrator always may.
    #[must_use]
    pub fn may_write_tag(&self, role: &str, path: &str) -> bool {
        role == ADMIN_ROLE
            || self
                .data
                .tag_write_roles
                .get(path)
                .is_none_or(|allowed| allowed.contains(role))
    }

    /// What a role may do. An unknown role may do nothing.
    #[must_use]
    pub fn permissions(&self, role: &str) -> BTreeSet<Permission> {
        self.data.roles.get(role).cloned().unwrap_or_default()
    }

    /// The role of an account, if the name and password are right.
    #[must_use]
    pub fn verify(&self, name: &str, password: &str) -> Option<String> {
        let account = self.data.accounts.get(name);
        let stored = account.map_or(self.decoy.as_str(), |account| account.password.as_str());
        let Ok(parsed) = PasswordHash::new(stored) else {
            return None;
        };
        let right = Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        account
            .filter(|_| right)
            .map(|account| account.role.clone())
    }

    /// Makes an access token for a tool (such as the MCP server) with a role, and returns it. It
    /// is shown once: only a hash is kept.
    ///
    /// # Errors
    ///
    /// The role does not exist, or the file cannot be written.
    pub fn create_token(&mut self, role: &str) -> Result<String, AccountError> {
        if !self.data.roles.contains_key(role) {
            return Err(AccountError::Unknown(format!("the role '{role}'")));
        }
        let token = crate::random_token();
        self.data
            .tokens
            .insert(crate::hash_token(&token), role.to_owned());
        self.save()?;
        Ok(token)
    }

    /// The role an access token has.
    #[must_use]
    pub fn token_role(&self, token: &str) -> Option<String> {
        self.data.tokens.get(&crate::hash_token(token)).cloned()
    }
}
