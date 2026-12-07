//! The public keys built into the studio and the runtime.
//!
//! A release is trusted when `SHA256SUMS.txt` carries a signature from either key.
//! The update key signs every release (its private half is a CI secret). The backup key
//! stays offline and only exists so the update key can be replaced: a release signed by
//! the backup key can ship a program that trusts a new update key.

/// Public key of the release signing key (CI secret `UPDATE_SIGNING_KEY`).
pub const UPDATE_KEY: &str = "RWRMCZpCZnB3UEr5eYfla3iCPV+0enubKyOLNLeLTTn2H7XcK1kvxVi6";

/// Public key of the offline backup key, used only to rotate the update key.
pub const BACKUP_KEY: &str = "RWTOixha9WxS+pAEanoBr9S1tt8jEANGWWSrfG3b+wjoGqTSeJoL0lzM";

/// Both keys, in the order they are tried.
pub const TRUSTED: [&str; 2] = [UPDATE_KEY, BACKUP_KEY];
