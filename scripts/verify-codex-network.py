"""Start a private Linux network namespace and enable only its loopback."""
import os
import sys
from pathlib import Path

if sys.platform != "linux":
    sys.exit("Linux user/network namespaces are required for verify:codex.")

path = str(Path(__file__).resolve())
namespace = os.readlink("/proc/self/ns/net")
if len(sys.argv) == 1:
    os.execvp("unshare", [
        "unshare", "--map-current-user", "--keep-caps", "--user", "--net",
        sys.executable, path, "--enable-loopback", namespace,
    ])

if len(sys.argv) != 3 or sys.argv[1] != "--enable-loopback" or sys.argv[2] == namespace:
    sys.exit("A newly isolated network namespace is required for verify:codex.")
if [line.split(":")[0].strip() for line in Path("/proc/net/dev").read_text().splitlines()[2:]] != ["lo"]:
    sys.exit("The verify:codex namespace must contain only loopback.")

import fcntl
import socket
import struct

with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
    def request(flags):
        return struct.pack("16sH22x", b"lo", flags)

    old = fcntl.ioctl(peer, 0x8913, request(0))  # SIOCGIFFLAGS
    flags = struct.unpack("16sH22x", old)[1]
    fcntl.ioctl(peer, 0x8914, request(flags | 1))  # SIOCSIFFLAGS, IFF_UP

os.environ["MIWATASHI_VERIFY_PARENT_NETNS"] = sys.argv[2]
os.execvp("setpriv", [
    "setpriv", "--bounding-set=-all", "--inh-caps=-all", "--ambient-caps=-all",
    "--no-new-privs", "node", str(Path(path).with_name("verify-product.mjs")), "--real-codex",
])
