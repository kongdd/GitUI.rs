import hashlib
import os
import stat
import subprocess
import sys
import uuid
from contextlib import ExitStack, contextmanager, suppress

DIRECTORY = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
CHANGED = "File changed. Refresh and try again."


@contextmanager
def opened(name, flags, parent=None):
    fd = os.open(name, flags, 0o600, dir_fd=parent)
    try:
        yield fd
    finally:
        os.close(fd)


@contextmanager
def parent_dir(parts):
    with ExitStack() as stack:
        fd = stack.enter_context(opened(b".", DIRECTORY))
        for name in parts[:-1]:
            fd = stack.enter_context(opened(name, DIRECTORY, fd))
        yield fd


def metadata(info):
    return info.st_dev, info.st_ino, info.st_mode, info.st_size, info.st_mtime_ns


def digest(parent, name, info):
    if stat.S_ISLNK(info.st_mode):
        return hashlib.sha256(os.readlink(name, dir_fd=parent)).hexdigest()
    if not stat.S_ISREG(info.st_mode):
        raise OSError("Refusing to move a directory or special file.")
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    with opened(name, flags, parent) as fd:
        before = os.fstat(fd)
        if metadata(before) != metadata(info) or before.st_ctime_ns != info.st_ctime_ns:
            raise OSError(CHANGED)
        sha = hashlib.sha256()
        for chunk in iter(lambda: os.read(fd, 65536), b""):
            sha.update(chunk)
        return sha.hexdigest()


def snapshot(parent, name):
    try:
        before = os.stat(name, dir_fd=parent, follow_symlinks=False)
    except FileNotFoundError:
        return "M"
    sha = digest(parent, name, before)
    after = os.stat(name, dir_fd=parent, follow_symlinks=False)
    if metadata(before) != metadata(after) or before.st_ctime_ns != after.st_ctime_ns:
        raise OSError(CHANGED)
    kind = "L" if stat.S_ISLNK(before.st_mode) else "F"
    return ":".join(map(str, (kind, *metadata(before), sha)))


def inspect(parts):
    try:
        with parent_dir(parts) as parent:
            return snapshot(parent, parts[-1])
    except FileNotFoundError:
        return "M"


@contextmanager
def trash_dir():
    git_dir = subprocess.check_output(["git", "rev-parse", "--absolute-git-dir"])[:-1]
    with opened(git_dir, DIRECTORY) as git:
        try:
            os.mkdir(b"gitui-trash", 0o700, dir_fd=git)
        except FileExistsError:
            pass
        with opened(b"gitui-trash", DIRECTORY, git) as trash:
            info = os.fstat(trash)
            if info.st_uid != os.geteuid() or info.st_mode & 0o077:
                raise OSError("GitUI Trash must be private.")
            yield trash


def move_checked(parts, path, expected, parent, item, recovery):
    name = parts[-1]
    if expected == "M" or snapshot(parent, name) != expected:
        raise OSError(CHANGED)
    create = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    with opened(b"path", create, item) as fd, open(fd, "wb", closefd=False) as metadata_file:
        metadata_file.write(path)
    # The destination is a file so rename cannot move a directory into Trash.
    with opened(b"file", create, item):
        pass
    try:
        os.rename(name, b"file", src_dir_fd=parent, dst_dir_fd=item)
    except OSError:
        os.unlink(b"file", dir_fd=item)
        raise
    try:
        with parent_dir(parts) as current:
            if os.path.samestat(os.fstat(parent), os.fstat(current)):
                if snapshot(item, b"file") == expected:
                    return
    except OSError:
        pass
    # Link back atomically only if the name is still free; never overwrite a newer edit.
    try:
        os.link(b"file", name, src_dir_fd=item, dst_dir_fd=parent, follow_symlinks=False)
        os.unlink(b"file", dir_fd=item)
    except OSError as error:
        raise OSError(f"{CHANGED} Displaced file kept in GitUI Trash: {recovery}") from error
    raise OSError(CHANGED)


def trash_file(parts, path, expected):
    with parent_dir(parts) as parent, trash_dir() as trash:
        item = b"item." + uuid.uuid4().hex.encode("ascii")
        os.mkdir(item, 0o700, dir_fd=trash)
        with opened(item, DIRECTORY, trash) as dest:
            try:
                move_checked(parts, path, expected, parent, dest, item.decode("ascii"))
            finally:
                try:
                    os.stat(b"file", dir_fd=dest, follow_symlinks=False)
                except FileNotFoundError:
                    with suppress(FileNotFoundError):
                        os.unlink(b"path", dir_fd=dest)
                    os.rmdir(item, dir_fd=trash)


def main():
    action, arg, *rest = sys.argv[1:]
    path = os.fsencode(arg)
    parts = path.split(b"/")
    if any(part in (b"", b".", b"..") for part in parts):
        raise OSError("Invalid working tree path.")
    if action == "state":
        print(inspect(parts), end="")
    else:
        trash_file(parts, path, rest[0])


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
