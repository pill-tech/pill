//! What a long-lived program is done with once it has started.

/// Lets go of the pages of this program's own relocation table: the loader
/// reads all of it as the program starts (9.5 MB of the hub's, 5.5 MB of the
/// node's) and nothing reads it again, yet it counts as the program's memory
/// for as long as it runs. They are the program file's own, unchanged, so a
/// page that were read again would only come back from it. How many bytes:
/// none where there is no such table, or not on 64-bit Linux. Call it once, first
/// thing in `main`.
pub fn release_relocations() -> usize {
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    return linux::release();
    #[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
    0
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod linux {
    /// `elf.h`'s tags of a relocation table's address and size.
    const DT_RELA: u64 = 7;
    const DT_RELASZ: u64 = 8;
    const DT_NULL: u64 = 0;

    /// An entry of the dynamic section (`Elf64_Dyn`).
    #[repr(C)]
    struct Dyn {
        tag: u64,
        value: u64,
    }

    /// The table of the first object listed, the program itself: where it is
    /// in memory and its bytes, held to one read-only segment of its file.
    fn table() -> Option<(usize, usize)> {
        unsafe extern "C" fn first(info: *mut libc::dl_phdr_info, _size: libc::size_t, out: *mut libc::c_void) -> libc::c_int {
            // SAFETY: the loader hands over its own record of a loaded object,
            // whole for as long as this runs, and `out` is `table`'s `found`.
            // The dynamic section is read to its end and no further. Nothing
            // here may panic (it is called from C): no sum is left unchecked.
            unsafe {
                let info = &*info;
                if info.dlpi_phdr.is_null() {
                    return 1;
                }
                let base = info.dlpi_addr as usize;
                let segments = std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize);
                let Some(dynamic) = segments.iter().find(|s| s.p_type == libc::PT_DYNAMIC) else { return 1 };
                let (mut at, mut size) = (0usize, 0usize);
                let entries = base.wrapping_add(dynamic.p_vaddr as usize) as *const Dyn;
                for n in 0..dynamic.p_memsz as usize / std::mem::size_of::<Dyn>() {
                    let entry = &*entries.add(n);
                    match entry.tag {
                        DT_NULL => break,
                        DT_RELA => at = entry.value as usize,
                        DT_RELASZ => size = entry.value as usize,
                        _ => {}
                    }
                }
                // No table, or only half said: an address of none would be
                // taken for the program's own first page.
                if at == 0 || size == 0 {
                    return 1;
                }
                // glibc writes the address in memory over the file's own, musl
                // leaves it: either is taken, where a segment nothing writes
                // to holds all of the table.
                let holds = |from: usize| {
                    let Some(to) = from.checked_add(size) else { return false };
                    segments.iter().filter(|s| s.p_type == libc::PT_LOAD && s.p_flags & (libc::PF_R | libc::PF_W) == libc::PF_R).any(|s| {
                        let start = base.wrapping_add(s.p_vaddr as usize);
                        from >= start && start.checked_add(s.p_filesz as usize).is_some_and(|end| to <= end)
                    })
                };
                if let Some(from) = [Some(at), base.checked_add(at)].into_iter().flatten().find(|from| holds(*from)) {
                    *out.cast::<Option<(usize, usize)>>() = Some((from, size));
                }
            }
            1
        }
        let mut found: Option<(usize, usize)> = None;
        // SAFETY: `first` writes an `Option<(usize, usize)>` to what it is
        // given, which is one that outlives the call.
        unsafe { libc::dl_iterate_phdr(Some(first), (&raw mut found).cast()) };
        found
    }

    /// The whole pages inside the table: none of what sits beside it.
    fn pages() -> Option<(usize, usize)> {
        let (from, size) = table()?;
        // SAFETY: it only reads a number of the system's.
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok().filter(|page| page.is_power_of_two())?;
        let (start, end) = (from.checked_add(page - 1)? & !(page - 1), from.checked_add(size)? & !(page - 1));
        (end > start).then(|| (start, end - start))
    }

    pub(super) fn release() -> usize {
        let Some((start, len)) = pages() else { return 0 };
        // SAFETY: whole pages of a read-only segment of the program's file,
        // never written: `MADV_DONTNEED` only unmaps them, and a later read
        // has the same bytes from the file.
        if unsafe { libc::madvise(start as *mut libc::c_void, len, libc::MADV_DONTNEED) } == 0 {
            len
        } else {
            0
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The table is this test program's, its bytes are the same after, and
        /// its pages are no longer held.
        #[test]
        fn a_programs_relocations_are_let_go_and_read_the_same() {
            let Some((start, len)) = pages() else {
                // Linked to a fixed address, or its table under a page.
                assert_eq!(release(), 0);
                return;
            };
            // SAFETY: `pages` holds it to a readable segment, mapped for good.
            let bytes = unsafe { std::slice::from_raw_parts(start as *const u8, len) };
            let before = crate::sha256::digest(bytes);
            // SAFETY: it only reads a number of the system's.
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
            // Whether this process holds the page at `start`: its entry's top
            // bit (`pagemap`, proc(5)), a number of this machine's own order.
            let held = |start: usize| {
                let mut entry = [0u8; 8];
                let file = std::fs::File::open("/proc/self/pagemap").unwrap();
                std::os::unix::fs::FileExt::read_exact_at(&file, &mut entry, (start / page * 8) as u64).unwrap();
                u64::from_ne_bytes(entry) & (1 << 63) != 0
            };
            assert!(held(start), "read just now");
            assert_eq!(release(), len);
            assert!(!held(start), "let go");
            assert_eq!(crate::sha256::digest(bytes), before, "and read again from the file");
        }
    }
}
