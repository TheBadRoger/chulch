"""Build chulch and optionally test it or package the Windows release."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent


def package(executable, metadata):
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    rust_docs = sysroot / "share/doc/rust"
    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as temp:
        archive = Path(temp) / "chulch-windows-x64.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, strict_timestamps=False) as z:
            z.write(executable, "chulch.exe")
            for path in [Path("LICENSE"), Path("README.md"), Path("install.ps1"), *sorted(Path("docs").glob("*.md"))]:
                z.write(path, path)
            z.write(rust_docs / "COPYRIGHT-library.html", "third-party/rust/COPYRIGHT-library.html")
            for path in sorted((rust_docs / "licenses").glob("*")):
                if path.is_file():
                    z.write(path, "third-party/rust/licenses/" + path.name)
            notices = []
            for crate in metadata["packages"]:
                if not crate["source"]:
                    continue
                name, version = crate["name"], crate["version"]
                notices.append(f"{name} {version}   {crate['license'] or crate['license_file']}")
                root = Path(crate["manifest_path"]).parent
                for path in sorted(root.rglob("*")):
                    if path.is_file() and (path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))
                                           or path.relative_to(root).as_posix() == crate["license_file"]):
                        z.write(path, f"third-party/{name}-{version}/{path.relative_to(root).as_posix()}")
            z.writestr("third-party/index.txt", "\n".join(sorted(notices)) + "\n")
        checksum = archive.with_suffix(".zip.sha256")
        checksum.write_text(hashlib.sha256(archive.read_bytes()).hexdigest() + "\n", encoding="ascii")
        os.replace(archive, dist / archive.name)
        os.replace(checksum, dist / checksum.name)
    print(dist / archive.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--test", action="store_true", help="run the Rust test suite")
    parser.add_argument("--package", action="store_true", help="create the Windows x64 ZIP and SHA-256 in dist/")
    options = parser.parse_args()
    os.chdir(ROOT)
    os.environ["CHULCH_BUILD_PYTHON"] = sys.executable
    flags = ["--release", "--locked"]
    meta_flags = []
    if options.package:
        version = subprocess.check_output(["rustc", "-vV"], text=True)
        host = next(line.split()[1] for line in version.splitlines() if line.startswith("host: "))
        if not host.startswith("x86_64-pc-windows-"):
            parser.error("packaging requires a Windows x64 Rust toolchain")
        flags.extend(["--target", host])
        meta_flags = ["--filter-platform", host]
    subprocess.run(["cargo", "build", *flags], check=True)
    if options.test:
        subprocess.run(["cargo", "test", *flags], check=True)
    if options.package:
        metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1", *meta_flags]))
        executable = Path(metadata["target_directory"]) / host / "release/chulch.exe"
        subprocess.run([executable, "--version"], check=True)
        package(executable, metadata)


if __name__ == "__main__":
    main()
