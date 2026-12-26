//! The seven managers' adapters, one file each, so each wave (`VS-2A` to
//! `VS-2G`) writes and tests its own apart from the others'.

use crate::*;

pub mod apple_passwords;
pub mod bitwarden;
pub mod dashlane;
pub mod keepassxc;
pub mod keeper;
pub mod onepassword;
mod private_home;
pub mod proton_pass;

pub use private_home::sweep_left_behind;

/// Every provider's own adapter, in [`VaultProvider::ALL`]'s order, each
/// built by its own `Default` (VS-1R): a provider that holds state (a
/// [`crate::cli::CommandRunner`], a database handle) makes it in its own
/// file, never here.
// Some are unit structs today (Apple Passwords, KeePassXC); fields added to
// one later (a handle) leave this list as it is, so `default()` stays.
#[allow(clippy::default_constructed_unit_structs)]
pub fn all() -> Vec<Box<dyn VaultSyncAdapter>> {
    vec![
        Box::new(apple_passwords::ApplePasswordsAdapter::default()),
        Box::new(onepassword::OnePasswordAdapter::default()),
        Box::new(bitwarden::BitwardenAdapter::default()),
        Box::new(proton_pass::ProtonPassAdapter::default()),
        Box::new(keeper::KeeperAdapter::default()),
        Box::new(dashlane::DashlaneAdapter::default()),
        Box::new(keepassxc::KeePassXcAdapter::default()),
    ]
}
