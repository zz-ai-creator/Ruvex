"""Split independent CI workspaces only when the change boundary is known."""
import os
import subprocess
from pathlib import PurePosixPath


def scope(paths):
    paths = list(map(PurePosixPath, paths))
    if paths and all(p.parts[0] == "research" for p in paths):
        return False, True
    if paths and all(p.parts[0] in ("crates", "apps") and p.suffix == ".rs" for p in paths):
        return True, False
    return True, True


if __name__ == "__main__":
    base = os.environ.get("BASE")
    shipping = research = True
    if base:
        try:
            changed = subprocess.check_output(["git", "diff", "--no-renames", "--name-only",
                                               "-z", base, "HEAD"])
            shipping, research = scope(filter(None, changed.decode().split(chr(0))))
        except (subprocess.CalledProcessError, UnicodeError):
            pass
    print(f"shipping={str(shipping).lower()}")
    print(f"research={str(research).lower()}")
