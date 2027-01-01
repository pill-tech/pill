# The harness sessions on an Isolated VM's own disk, copied to and from the
# folder it shares with its machine. Run in the guest, as its user, by the node
# (`super::sessions`):
#
#   disk_sessions.py keep    <harnesses> <shared folder> [<harness to copy first>]
#   disk_sessions.py restore <harnesses> <shared folder>
#
# <harnesses>: JSON, a list of {harness, kept, paths, emptied}. Only `paths` of
# ~/.pill-harness/<harness> are ever copied, either way, and of those only plain
# files. What of a database is a sign-in (`emptied`) is taken out on this disk:
# the shared folder never has it, not for a moment.
#
# What is kept is only ever replaced by a VM that has all of it: one that was
# given it and could not take it all keeps nothing until it has.
import contextlib, errno, fcntl, json, os, shutil, signal, sqlite3, stat, sys, threading, time
from urllib.parse import quote

BASE = os.path.join(os.environ.get("HOME") or "/home/pill", ".pill-harness")
# Of a harness's folder here. RESTORING: a restore is under way, or was cut short;
# RESTORED: all that was kept is here, but for what is to be set aside. KEPT: what
# was kept last is this disk's, and what that was.
RESTORED, RESTORING, KEPT = ".pill-restored", ".pill-restoring", ".pill-kept"
# In the two folders: the paths a restore has put in place, and the files of them it
# has not; those files, for this disk has its own by their names or they could not be
# read: they are to be set aside as this disk's take the place of what is kept.
PLACED, OLDER = ".placed", ".older"
# Beside what is kept, in the shared folder: the next one, and the one before.
# (The one before is put back by the machine too: `sessions::mend`.)
NEXT, BEFORE = ".pill-next-", ".pill-before-"
# In what is kept: what was set aside, by the time it was. Never given back, nor
# ever removed but with the thread.
ASIDE = ".pill-aside"
# A sign-in's file, wherever it is.
SIGN_INS = {"auth.json", "mcp-auth.json", "acp_token.json", "google_accounts.json", "oauth_creds.json", ".credentials.json"}
# The most of one harness that is kept; and the seconds this may take, which hold
# a slow disk to less.
MOST_BYTES, MOST_FILES = 1 << 30, 100_000
MOST_SECONDS = 60
# Those it may wait before them, for another that copies: a little more than that
# one has.
WAIT_SECONDS = MOST_SECONDS + 5
# What it exits with when it ran out of either.
LATE = 124
# How long a database may be held by another before it is let be.
STUCK_SECONDS = 3
# Longer than a file's times may lag behind the clock: something written after a
# look has other times than one written this long before it.
SETTLED_NS = 100_000_000
# How long before what could not be copied is tried once more.
AGAIN_SECONDS = 0.2
# How long a folder of the shared one is asked to move again, and all of them
# together: on Windows none moves while anything in it is open, as a virus scanner
# has it for a moment. (As the machine does: `sessions::Patience`.)
MOVE_SECONDS, MOVES_SECONDS = 1, 3
FOLDER = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW


# What it is at, for when it runs out of time; and how long it has waited for
# folders to move.
at_work, waited = "", 0


class Unreadable(OSError):
    """What was to be copied could not be read: no fault of where it was to go."""


@contextlib.contextmanager
def reading():
    try:
        yield
    except FileNotFoundError:
        raise
    except OSError as err:
        raise Unreadable(err.errno, err.strerror, err.filename) from err


def say(row, *words):
    print(f"pill: {row['harness']}:", *words, file=sys.stderr)


def ends_by_itself():
    """Has the alarm end this, and say why. In a thread that waits for it: a
    handler would not run while SQLite waits for a file."""
    signal.pthread_sigmask(signal.SIG_BLOCK, [signal.SIGALRM])

    def late():
        signal.sigwait([signal.SIGALRM])
        # The next one ends it outright, should nobody take what it says.
        signal.alarm(1)
        signal.pthread_sigmask(signal.SIG_UNBLOCK, [signal.SIGALRM])
        try:
            os.write(2, f"pill: out of time: {at_work}\n".encode(errors="replace"))
        finally:
            os._exit(LATE)

    threading.Thread(target=late, daemon=True).start()


def move(at, to):
    """Renames a folder of the shared one, asked again for a while."""
    global waited
    began = time.monotonic()
    most = min(MOVE_SECONDS, MOVES_SECONDS - waited)
    try:
        while True:
            try:
                return os.rename(at, to)
            except FileNotFoundError:
                raise
            except OSError:
                if time.monotonic() - began >= most:
                    raise
            time.sleep(0.02)
    finally:
        waited += time.monotonic() - began


def kind(at):
    try:
        mode = os.lstat(at).st_mode
    except (FileNotFoundError, NotADirectoryError):
        return None
    return "dir" if stat.S_ISDIR(mode) else "file" if stat.S_ISREG(mode) else "other"


def remove(at):
    if kind(at) == "dir":
        shutil.rmtree(at)
    elif kind(at):
        os.unlink(at)


@contextlib.contextmanager
def held_folder(root, place):
    """The folder of `place` below `root`, held open, and the name in it: no link
    is followed on the way there."""
    *folders, name = place.split("/")
    at = os.open(root, FOLDER)
    try:
        for folder in folders:
            below = os.open(folder, FOLDER, dir_fd=at)
            os.close(at)
            at = below
        yield at, name
    finally:
        os.close(at)


def opened(root, place):
    """The plain file `place` below `root`, and nothing else in its place."""
    with held_folder(root, place) as (folder, name):
        fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise OSError(errno.EINVAL, "no plain file")
    return os.fdopen(fd, "rb")


def stands(root, place):
    """What is at `place` below `root`, where every folder on the way is one."""
    at = root
    for part in place.split("/"):
        if kind(at) is None:
            return None
        if kind(at) != "dir":
            raise OSError(errno.ENOTDIR, "no folder", at)
        at = os.path.join(at, part)
    return kind(at)


def in_the_way(root, path, place):
    """Whether what is at `path` below `root`, or on the way from there to
    `place`, is no folder."""
    parts = place.split("/")
    return any(kind(os.path.join(root, *parts[:n])) not in (None, "dir") for n in range(path.count("/") + 1, len(parts)))


def make_folders(root, place):
    """The folders `place` is in below `root`, made where there are none."""
    at = root
    for part in place.split("/")[:-1]:
        at = os.path.join(at, part)
        if kind(at) is None:
            os.mkdir(at)
        elif kind(at) != "dir":
            raise OSError(errno.ENOTDIR, "no folder", at)


def is_database(root, place):
    with opened(root, place) as file:
        return file.read(16) == b"SQLite format 3\0"


def plain_files(root, path, missed):
    """The plain files at `path` below `root`, by their places below it. No link
    is followed, on the way there or below. `missed`: the folders that could not
    be looked in are added to it."""

    def cannot(err):
        if err.errno != errno.ENOENT:
            missed.append(os.path.relpath(err.filename, root))

    at = root
    for part in path.split("/"):
        if kind(at) != "dir":
            return
        at = os.path.join(at, part)
    if kind(at) == "file":
        yield path
    elif kind(at) == "dir":
        for folder, folders, names in os.walk(at, onerror=cannot):
            folders.sort()
            for name in sorted(names):
                if kind(os.path.join(folder, name)) == "file":
                    yield os.path.relpath(os.path.join(folder, name), root)


def sessions(root, paths, missed):
    """What of `paths` is a session's: no sign-in, no lock, and no part of a
    database but the database, whose copy is whole without them."""
    for path in paths:
        for place in plain_files(root, path, missed):
            name = os.path.basename(place)
            if name in SIGN_INS or name.endswith(".lock"):
                continue
            whole = next((place[: -len(end)] for end in ("-wal", "-shm", "-journal") if place.endswith(end)), None)
            if whole and kind(os.path.join(root, whole)) == "file":
                try:
                    if is_database(root, whole):
                        continue
                except OSError:
                    continue
            yield place


def look(root, places):
    """What `places` are now, and their size: the same again only if nothing was
    written since. Empty where that cannot be told, as something is written now."""
    for again in (True, False):
        seen, size, last = [], 0, 0
        for place in places:
            for end in ("", "-wal", "-journal"):
                try:
                    at = os.lstat(os.path.join(root, place + end))
                except FileNotFoundError:
                    continue
                if at.st_size or not end:
                    seen.append([place + end, at.st_ino, at.st_size, at.st_mtime_ns, at.st_ctime_ns])
                    size, last = size + at.st_size, max(last, at.st_ctime_ns)
        if len(seen) > MOST_FILES or size > MOST_BYTES:
            raise ValueError(f"{len(seen)} files of {size >> 20} MiB are more than is kept")
        if time.time_ns() - last >= SETTLED_NS:
            return json.dumps(seen), size
        if again:
            time.sleep(2 * SETTLED_NS / 1e9)
    return "", size


def copy_file(root, place, to):
    with reading():
        file = opened(root, place)
    with file:
        at = os.fstat(file.fileno())
        with open(os.open(to, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600 | at.st_mode & 0o100), "wb") as out:
            # No more than it was: one that is written to all the while ends too.
            left = at.st_size
            while left:
                with reading():
                    part = file.read(min(left, 1 << 20))
                if not part:
                    break
                out.write(part)
                left -= len(part)
    os.utime(to, ns=(at.st_atime_ns, at.st_mtime_ns))


def link_file(root, place, to):
    """The same file by another name, where that can be; else a copy."""
    os.makedirs(os.path.dirname(to), exist_ok=True)
    try:
        os.link(os.path.join(root, place), to, follow_symlinks=False)
    except (OSError, NotImplementedError):
        copy_file(root, place, to)


def copy_database(root, place, to, emptied):
    """A whole copy of a database, one in use too, in one file. The tables whose
    names hold a word of `emptied` have no row in it, nor in its unused pages."""
    with opened(root, place) as file:
        at = os.fstat(file.fileno())

    # SQLite opens it by its name: it is to be the same file, before and after.
    # (Looked at, not opened: closing it would end SQLite's own hold on it.)
    def the_same():
        with held_folder(root, place) as (folder, name):
            now = os.stat(name, dir_fd=folder, follow_symlinks=False)
        if (now.st_dev, now.st_ino) != (at.st_dev, at.st_ino):
            raise ValueError("another took its place")

    least, since = None, time.monotonic()

    def goes_on(status, left, _):
        nonlocal least, since
        if status in (0, 101) and (least is None or left < least):
            least, since = left, time.monotonic()
        elif time.monotonic() - since > STUCK_SECONDS:
            raise sqlite3.OperationalError("it is in use")

    held = sqlite3.connect(f"file:{quote(os.path.join(root, place))}?mode=ro", uri=True, timeout=2, isolation_level=None)
    try:
        the_same()
        log = held.execute("pragma journal_mode").fetchone()[0]
        if log == "wal":
            # As it is at this moment, whatever is written meanwhile. (Any other
            # is let go between two parts, or nobody could write to it.)
            held.execute("begin")
            held.execute("select count(*) from sqlite_master").fetchone()
        made = sqlite3.connect(to, isolation_level=None)
        try:
            held.backup(made, pages=1024, progress=goes_on, sleep=0.05)
            the_same()
            made.execute("pragma journal_mode = delete")
            if emptied:
                empty(made, emptied)
            # As its harness had it.
            if log == "wal":
                made.execute("pragma journal_mode = wal")
        finally:
            made.close()
    finally:
        held.close()
    os.utime(to, ns=(at.st_atime_ns, at.st_mtime_ns))


def empty(made, emptied):
    made.execute("pragma foreign_keys = off")
    made.execute("pragma secure_delete = on")
    for (name,) in made.execute("select name from sqlite_master where type = 'table'").fetchall():
        if any(word in name.lower() for word in emptied):
            table = '"' + name.replace('"', '""') + '"'
            for (trigger,) in made.execute("select name from sqlite_master where type = 'trigger' and tbl_name = ?", (name,)).fetchall():
                raise ValueError(f"a trigger on {name}: {trigger}")
            made.execute(f"delete from {table}")
            if made.execute(f"select count(*) from {table}").fetchone()[0]:
                raise ValueError(f"{name} was not emptied")
    made.execute("vacuum")


def mend(shared, kept):
    """What a swap cut short set aside is the one kept again."""
    before = os.path.join(shared, BEFORE + kept)
    if kind(before) == "dir" and kind(os.path.join(shared, kept)) is None:
        move(before, os.path.join(shared, kept))


def written(row, shared):
    """What there is to copy of a harness: its files, what they are now, and their
    size. None where there is nothing new."""
    root, target = os.path.join(BASE, row["harness"]), os.path.join(shared, row["kept"])
    if kind(root) is None:
        return None
    if kind(root) != "dir":
        raise ValueError("its folder is none")
    note = os.path.join(root, KEPT)
    if kind(os.path.join(root, RESTORING)):
        raise ValueError("the sessions kept before are not all in this VM yet: they stay, and none of this VM's are kept")
    mend(shared, row["kept"])
    if kind(target) not in (None, "dir"):
        raise ValueError(f"{row['kept']} is no folder")
    if kind(target) == "dir" and not kind(os.path.join(root, RESTORED)) and kind(note) != "file":
        raise ValueError("the sessions kept before were never given to this VM: they stay, and none of this VM's are kept")
    missed = []
    places = list(sessions(root, row["paths"], missed))
    seen, size = look(root, places)
    if seen and not missed and kind(target) == "dir" and kind(note) == "file":
        with open(note) as file:
            if file.read() == seen:
                return None
    return {"row": row, "places": places, "missed": missed, "seen": seen, "size": size}


def write_note(note, text):
    remove(note + ".part")
    with open(os.open(note + ".part", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
        file.write(text)
    os.replace(note + ".part", note)


def set_aside(target, following, older):
    """What was set aside before is in the next one too, and with it `older`, the
    files of the last one that this disk never took. What of those is now, and
    where."""
    missed = []
    for place in plain_files(target, ASIDE, missed):
        link_file(target, place, os.path.join(following, place))
    if missed:
        raise OSError(errno.EIO, "what was set aside could not be read")
    there = os.path.join(target, ASIDE)
    # After the last: one before it may have been removed.
    taken = [int(name) for name in os.listdir(there) if name.isdecimal()] if kind(there) == "dir" else []
    into = f"{ASIDE}/{max(taken, default=0) + 1}"
    those = [place for place in older if stands(target, place) == "file"]
    for place in those:
        link_file(target, place, os.path.join(following, into, place))
    return those, into


def keep(due, shared):
    row, places, missed = due["row"], due["places"], due["missed"]
    root, target = os.path.join(BASE, row["harness"]), os.path.join(shared, row["kept"])
    following, before = os.path.join(shared, NEXT + row["kept"]), os.path.join(shared, BEFORE + row["kept"])
    note, older = os.path.join(root, KEPT), os.path.join(root, RESTORED, OLDER)
    here = [KEPT + ".db" + end for end in ("", "-wal", "-shm", "-journal")]
    whole, copied, had = not missed, 0, set(sessions(target, row["paths"], []))
    for folder in missed:
        say(row, folder, "could not be looked in")

    def as_before(place):
        try:
            link_file(target, place, os.path.join(following, place))
        except OSError as err:
            say(row, place, "nor as it was kept before:", err)

    remove(following)
    for place in places:
        to = os.path.join(following, place)
        os.makedirs(os.path.dirname(to), exist_ok=True)
        # (One that holds a sign-in, a file named outright, is copied as a
        # database or not at all.)
        emptied = row["emptied"] if place in row["paths"] else []
        try:
            if emptied or is_database(root, place):
                for part in here:
                    remove(os.path.join(root, part))
                copy_database(root, place, os.path.join(root, here[0]), emptied)
                copy_file(root, here[0], to)
            else:
                copy_file(root, place, to)
            copied += 1
        except FileNotFoundError:
            remove(to)  # Gone since it was listed.
        except (OSError, sqlite3.Error, ValueError) as err:
            say(row, place, err)
            remove(to)
            whole = False
            if place in had:
                as_before(place)
    for part in here:
        remove(os.path.join(root, part))
    if not copied:
        remove(following)
        return whole
    for place in sorted(had):
        if any(place.startswith(folder + "/") for folder in missed) and not kind(os.path.join(following, place)):
            as_before(place)
    those = []
    if kind(target) == "dir":
        outdated = []
        with contextlib.suppress(FileNotFoundError):
            with open(older) as file:
                outdated = json.load(file)
        those, into = set_aside(target, following, outdated)
    # From here what is kept is this disk's.
    write_note(note, "")
    remove(before)
    if kind(target) == "dir":
        move(target, before)
    try:
        move(following, target)
    except OSError:
        mend(shared, row["kept"])
        raise
    if those:
        # (For the node's log: it asked for this, and a restore is heard by its
        # harness alone.)
        some = ", ".join(those[:3]) + (", ..." if len(those) > 3 else "")
        say(row, f"set aside {len(those)} of the files kept before, in {into}: this VM has its own by those names, or could not read them ({some})")
    remove(older)
    remove(before)
    if whole:
        write_note(note, due["seen"])
    return whole


def restore(row, shared):
    root = os.path.join(BASE, row["harness"])
    if kind(root) is None:
        os.mkdir(root)
    if kind(root) != "dir":
        raise ValueError("its folder is none")
    done, stage = os.path.join(root, RESTORED), os.path.join(root, RESTORING)
    if kind(done):
        return True
    # Cut short before, or not whole: its harness has run since, and what it wrote
    # is newer than what is kept.
    again, placed, older = kind(stage) == "dir", [], []
    if again:
        with contextlib.suppress(FileNotFoundError, ValueError):
            with open(os.path.join(stage, PLACED)) as file:
                placed, older = json.load(file)
        for name in os.listdir(stage):
            if name != PLACED:
                remove(os.path.join(stage, name))
    else:
        remove(stage)
        os.mkdir(stage)
    mend(shared, row["kept"])
    source = os.path.join(shared, row["kept"])
    if kind(source) not in (None, "dir"):
        raise ValueError(f"{row['kept']} is no folder")
    # Of this very disk, and older than it, once this disk's were kept.
    given = kind(source) == "dir" and kind(os.path.join(root, KEPT)) != "file"
    whole, all_here = True, True
    for path in row["paths"] if given else []:
        if path not in placed:
            taken, path_here, here = take(row, source, root, stage, path, again)
            whole, all_here, older = whole and taken, all_here and path_here, older + here
            if path_here:
                placed.append(path)
                write_note(os.path.join(stage, PLACED), json.dumps([placed, older]))
    if not all_here:
        return False
    for name in os.listdir(stage):
        remove(os.path.join(stage, name))
    if older:
        say(row, len(older), "of the files kept before are not in this VM, which has its own by those names or could not read them: they are set aside")
        write_note(os.path.join(stage, OLDER), json.dumps(older))
    # At once: never both, nor neither.
    os.rename(stage, done)
    return whole


def take(row, source, root, stage, path, again):
    """Puts what is kept at `path` in its place, all of it or none. Whether each
    file could be copied, whether it is in place, and the files that are not, for
    this disk has its own or they could not be read, `again` and after a second
    try. One there was no room for is no such file: it is asked for the next time."""
    missed, due, staged, older, failed = [], [], [], [], {}
    to = os.path.join(root, path)
    if stands(root, path) == "dir" and not os.listdir(to):
        os.rmdir(to)
    new = stands(root, path) is None
    for place in sessions(source, [path], missed):
        if not new and in_the_way(root, path, place):
            older.append(place)
        elif not new and stands(root, place):
            here, there = os.lstat(os.path.join(root, place)), os.lstat(os.path.join(source, place))
            # (The same: put there by a restore that was cut short.)
            if (here.st_size, here.st_mtime_ns) != (there.st_size, there.st_mtime_ns):
                older.append(place)
        else:
            due.append(place)

    def stage_all(places):
        for place in places:
            failed.pop(place, None)
            try:
                make_folders(stage, place)
                copy_file(source, place, os.path.join(stage, place))
                staged.append(place)
            except OSError as err:
                failed[place] = err
                remove(os.path.join(stage, place))

    stage_all(due)
    if failed:
        time.sleep(AGAIN_SECONDS)
        stage_all(list(failed))
    for place, err in failed.items():
        say(row, place, err)
    for folder in missed:
        say(row, folder, "could not be looked in")
    unread = [place for place, err in failed.items() if isinstance(err, (Unreadable, FileNotFoundError))]
    if missed or len(unread) < len(failed) or unread and not again:
        # (Nor is its room taken meanwhile.)
        remove(os.path.join(stage, path))
        return False, False, []
    if staged and new:
        make_folders(root, path)
        os.rename(os.path.join(stage, path), to)
    elif staged:
        for place in staged:
            make_folders(root, place)
            if kind(os.path.join(root, place)) is None:
                os.rename(os.path.join(stage, place), os.path.join(root, place))
    return not failed, True, older + unread


def main():
    global at_work
    does, rows, shared = sys.argv[1], json.loads(sys.argv[2]), sys.argv[3]
    first = sys.argv[4] if len(sys.argv) > 4 else None
    os.umask(0o077)
    # Whoever started it: nothing half copied is ever in place.
    ends_by_itself()
    if kind(BASE) is None:
        if does == "keep":
            return 0
        os.makedirs(BASE)
    if kind(BASE) != "dir":
        raise SystemExit("pill: ~/.pill-harness is no folder")
    whole = True

    def each(does, those):
        global at_work
        nonlocal whole
        for one in those:
            at_work = f"{MOST_SECONDS} seconds were not enough, and ended amid the sessions of {one.get('row', one)['harness']}: what was kept before stays"
            try:
                yield does(one, shared)
            except (OSError, sqlite3.Error, ValueError) as err:
                say(one.get("row", one), err)
                whole = False

    # One at a time: what it waits for another is none of its own time.
    at_work = f"another copy of this VM's sessions did not end in {WAIT_SECONDS} seconds: none was begun"
    signal.alarm(WAIT_SECONDS)
    with open(os.open(os.path.join(BASE, ".pill-sessions.lock"), os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600), "r+") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        signal.alarm(MOST_SECONDS)
        if does == "restore":
            did = list(each(restore, rows))
        else:
            # Whose run ended first, then the least: one that takes all the time
            # there is keeps none of the others from being copied.
            due = [one for one in each(written, rows) if one]
            did = list(each(keep, sorted(due, key=lambda one: (one["row"]["harness"] != first, one["size"]))))
    return 0 if whole and all(did) else 1


sys.exit(main())
