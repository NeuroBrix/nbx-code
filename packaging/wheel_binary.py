"""wheel_binary.py <wheel> <program>: the wheel carries <program> as its `nibux`, byte for byte.

On macOS the release signs and notarizes the binary after cargo builds it (packaging/macos_sign.sh); maturin then
packs the wheel from cargo's output, which a rebuild of its own could replace with an unsigned binary. This puts the
signed one in the wheel explicitly: its `<name>.data/scripts/<program's name>` entry gets those bytes (kept
executable, as the entry was) and its line in RECORD their sha256 and size, so pip installs exactly the notarized
program. Refused (exit 1, said why) when the wheel has no such entry, or more than one.
"""
import base64
import hashlib
import os
import sys
import zipfile


def digest(data: bytes) -> str:
    return "sha256=" + base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()


def main(wheel: str, program: str) -> int:
    data = open(program, "rb").read()
    name = os.path.basename(program)
    with zipfile.ZipFile(wheel) as src:
        infos = src.infolist()
        targets = [i for i in infos if i.filename.endswith(".data/scripts/" + name)]
        records = [i for i in infos if i.filename.endswith(".dist-info/RECORD")]
        if len(targets) != 1 or len(records) != 1:
            print(f"wheel_binary.py: {wheel} has {len(targets)} program(s) named {name} and {len(records)} RECORD:"
                  " one of each expected", file=sys.stderr)
            return 1
        entry = targets[0].filename
        lines = src.read(records[0]).decode().splitlines()
        lines = [f"{entry},{digest(data)},{len(data)}" if line.startswith(entry + ",") else line for line in lines]
        out = wheel + ".partial"
        with zipfile.ZipFile(out, "w") as dst:
            for info in infos:                       # same order, names, modes and compression
                if info.filename == entry:
                    body = data
                elif info is records[0]:
                    body = ("\n".join(lines) + "\n").encode()
                else:
                    body = src.read(info)
                dst.writestr(info, body, compress_type=info.compress_type)
    os.replace(out, wheel)
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print("usage: wheel_binary.py <wheel> <program>", file=sys.stderr)
        sys.exit(64)
    sys.exit(main(sys.argv[1], sys.argv[2]))
