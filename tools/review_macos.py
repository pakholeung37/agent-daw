"""Launch the development viewer in a macOS app bundle with a stable identity."""
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile

subprocess.run(["cargo", "build", "--locked", "-p", "daw-viewer"], check=True)
bundle = Path("target/Agent DAW.app/Contents")
(bundle / "MacOS").mkdir(parents=True, exist_ok=True)
exe = bundle / "MacOS/daw-viewer"
# Keep an already-running review window on its old executable. macOS also
# caches signatures by inode, so publish the rebuilt binary by replacement.
with tempfile.TemporaryDirectory(dir=exe.parent) as stage:
    staged = Path(stage) / exe.name
    shutil.copy2("target/debug/daw-viewer", staged)
    staged.replace(exe)
(bundle / "Info.plist").write_bytes(plistlib.dumps({
    "CFBundleName": "Agent DAW",
    "CFBundleIdentifier": "local.agent-daw.viewer",
    "CFBundleExecutable": exe.name,
    "CFBundlePackageType": "APPL",
    "CFBundleShortVersionString": "0.1.0",
    "CFBundleVersion": "1",
    "NSHighResolutionCapable": True,
}))
subprocess.run(["codesign", "--force", "--sign", "-", bundle.parent], check=True)
subprocess.run([exe, *sys.argv[1:]], check=True)
