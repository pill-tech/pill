//! What an adoption keeps, put back on Windows where a run shut this user out
//! of a folder in it.

use std::ffi::OsString;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{SetKernelObjectSecurity, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

use super::super::{read_secrets, Clipboard, Runner, LEFT_BEHIND};
use super::*;

/// The right to write an access list, and what opening a folder itself takes.
const WRITE_DAC: u32 = 0x0004_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// A folder no one but an administrator may open or delete, as a run makes
/// one: not empty, its owner's rights taken. Held open from before with the
/// right to undo that, which dropping it does, so a test that fails leaves
/// nothing only an administrator can clear.
struct Shut(std::fs::File);

impl Shut {
    fn make(folder: &Path) -> Shut {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("f"), "x").unwrap();
        let held = std::fs::OpenOptions::new().access_mode(WRITE_DAC).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(folder).unwrap();
        let shut = Shut(held);
        shut.list("D:P(D;;FA;;;S-1-3-4)").unwrap();
        let removed = std::fs::remove_dir_all(folder).map_err(|err| err.kind());
        assert_eq!(removed, Err(std::io::ErrorKind::PermissionDenied), "the premise: it is shut, and the plain deletion stops at it");
        shut
    }

    /// Gives it the access list `sddl`, by the handle held: once it is shut not
    /// even its owner opens it by its path to write another.
    fn list(&self, sddl: &str) -> std::io::Result<()> {
        let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let mut list: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a NUL-ended string; what it makes is freed once, below.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut list, null_mut()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: an open handle and a descriptor alive for the call.
        let given = match unsafe { SetKernelObjectSecurity(self.0.as_raw_handle(), DACL_SECURITY_INFORMATION, list) } {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        };
        // SAFETY: made above, and not used again.
        unsafe { LocalFree(list) };
        given
    }
}

impl Drop for Shut {
    fn drop(&mut self) {
        let undone = self.list("D:P(A;OICI;FA;;;WD)");
        assert!(undone.is_ok() || std::thread::panicking(), "{undone:?}");
    }
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).map(|entries| entries.map(|entry| entry.unwrap().path()).collect()).unwrap_or_default()
}

/// Put back where a copy set aside earlier is in the way, with a folder in it
/// that only an administrator may delete: that folder is moved to
/// [`LEFT_BEHIND`], the rest of the copy is deleted, and the profile is as it
/// was before. Needs no administrator, and is for a user who is none.
#[test]
fn a_profile_is_put_back_past_a_folder_only_an_administrator_may_delete() {
    let dir = std::env::temp_dir().join(format!("pill-signin-shut-after-{}", uuid::Uuid::new_v4().simple()));
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let system = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
    let runner = Runner { data: data.clone(), path: OsString::from(system), clipboard: Clipboard::Unavailable, mcp: None };
    let (live, file) = (runner.profile_dir("railway", "work").unwrap(), runner.secrets_file("railway", "work").unwrap());
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("auth.json"), "before").unwrap();
    let secrets = [("RAILWAY_API_TOKEN".to_owned(), "the-old-token-kept-001".to_owned()), ("OTHER".to_owned(), "another-value-kept".to_owned())];
    runner.secrets_set("railway", "work", &SecretMap(secrets.clone().into())).unwrap();

    // An adoption the node stopped dead in, once the copy was in the
    // profile's place and its secrets written.
    let mut found = Found::secrets(vec![("RAILWAY_API_TOKEN", "railway-example-token-01".into())], None);
    found.files = vec![("auth.json", b"after".to_vec())];
    let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &found).unwrap());
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != Step::SecretsWritten, "stopped"))));
    assert!(stopped.is_err());
    let at = staged.at.clone();
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "after", "the premise: the copy is in the profile's place");

    let (after, left_behind) = (at.join(AFTER), data.join(DIR).join(LEFT_BEHIND));
    let shut = Shut::make(&after.join("made").join("shut"));
    std::fs::write(after.join("made").join("beside"), "x").unwrap();
    assert!(!left_behind.exists());

    let record = Record::read(&at).unwrap().unwrap();
    put_back(&runner, &at, &record).unwrap();
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
    assert_eq!(read_secrets(&file).unwrap(), BTreeMap::from(secrets));
    assert!(!after.join("made").exists(), "the earlier one is gone");
    assert_eq!(std::fs::read_to_string(after.join("auth.json")).unwrap(), "after", "and the copy put back from is set aside in its place");
    let places = entries(&left_behind);
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!(entries(&places[0]).len(), 1, "the shut folder alone is moved there");

    // The start after clears the adoption, and nothing of what was moved.
    assert_eq!(sweep(&data), 1);
    assert_eq!(under_way(&data), Ok(Vec::new()));
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
    assert_eq!(entries(&left_behind), places);

    // It is the folder a run shut: opened up again, what was in it is there.
    drop(shut);
    assert_eq!(std::fs::read_to_string(entries(&places[0])[0].join("f")).unwrap(), "x");
    std::fs::remove_dir_all(&dir).unwrap();
}
