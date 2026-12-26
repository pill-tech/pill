//! `pill-hub reset-devices`: the way back in for an owner whose every
//! paired device is lost, on the hub's own machine and with the hub
//! stopped.
//!
//! Once an owner has a device paired, the local key alone pairs no other
//! (`socket`): the hub that runs never takes this from its socket either,
//! and no command asks for it. It is done here, on the record itself, by a
//! program that first makes sure no hub runs on the folder:
//!
//! - nothing answers on the hub's socket;
//! - no `pill-watchdog` holds `<data>/watchdog.lock`: one that does is about
//!   to start a hub that stopped or crashed;
//! - nobody else has `record.db` open ([`SqliteStore::open_alone`]). This is
//!   the one a caller cannot talk its way past: the socket's file can be
//!   deleted under a hub that runs, its lock on the record cannot be let go.
//!
//! Every device is revoked, as its own member would revoke it, so the lost
//! ones lose their access and the record says when. The hub is then as at
//! its first launch: `pill-hub cmd device.pair_link` makes the first link
//! again, and the desktop app pairs itself when it is next opened.

use std::path::Path;

use pill_proto::command::OnDevice;
use pill_proto::{Actor, Command, Device, Envelope, Member, MemberRole};
use pill_record::{RecordStore, SqliteStore};

use crate::clock::Clock;
use crate::config::Config;

/// Why nothing was done: the hub runs.
pub const RUNNING: &str = "the hub is running: stop it first (quit Pill, or stop its service), then run this again";

/// The device rows that lost their access, by name, in the order they were
/// paired. None were left with it.
pub fn reset_devices(config: &Config, clock: &dyn Clock) -> Result<Vec<Device>, String> {
    let path = config.record_path();
    if !path.is_file() {
        return Err(format!("{}: no workspace has been made here yet", config.data.display()));
    }
    if answers(&config.socket) {
        return Err(RUNNING.into());
    }
    // Held until the end, so no watchdog starts a hub meanwhile.
    let _watchdog = watchdog_lock(&config.data)?;
    let store = SqliteStore::open_alone(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut store = store.ok_or(RUNNING)?;
    let said = |err: pill_record::StoreError| err.to_string();
    let members = store.all::<Member>().map_err(said)?;
    // A device of nobody's (from before devices were a member's) is any
    // member's to revoke. One whose member was removed lets nobody in.
    let with_access = |id: &pill_proto::MemberId| members.iter().any(|row| &row.id == id && !row.revoked);
    let owner = members.iter().find(|row| row.role == MemberRole::Owner && !row.revoked).map(|row| row.id.clone());
    let mut devices: Vec<Device> = store.all::<Device>().map_err(said)?.into_iter().filter(|row| !row.revoked).collect();
    devices.sort_by_key(|row| row.created_rev);
    let now = clock.now();
    let mut revoked = Vec::new();
    for device in devices {
        let member = match &device.member {
            Some(of) if with_access(of) => of.clone(),
            Some(_) => continue,
            None => owner.clone().ok_or("the workspace has no owner")?,
        };
        let revoke = Command::DeviceRevoke(OnDevice { device: device.id.clone() });
        store.apply(&Envelope::new(format!("reset-devices:{}:{now}", device.id), Actor::Member { member }, revoke), now).map_err(|why| format!("{}: {why}", device.name))?;
        revoked.push(device);
    }
    Ok(revoked)
}

/// Whether a hub answers on the socket at `path`.
#[cfg(unix)]
fn answers(path: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(path).is_ok()
}

#[cfg(windows)]
fn answers(path: &Path) -> bool {
    crate::win_os::connect_pipe_from_file_sync(path, std::time::Duration::from_secs(1)).is_ok()
}

/// `<data>/watchdog.lock`, as `pill-watchdog` holds it while it runs.
fn watchdog_lock(data: &Path) -> Result<std::fs::File, String> {
    let path = data.join("watchdog.lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(RUNNING.into()),
        Err(std::fs::TryLockError::Error(err)) => Err(format!("{}: {err}", path.display())),
    }
}
