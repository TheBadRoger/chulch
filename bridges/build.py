"""Compile the three embedded Java providers into Cargo's OUT_DIR."""
import hashlib
import http.client
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

SOURCE = Path(__file__).resolve().parent / "src/chulch"
MIRROR = "https://bmclapi2.bangbang93.com/maven"
FORGE = "https://maven.minecraftforge.net"
NEO = "https://maven.neoforged.net/releases"
FORGE_API = [
    (FORGE, "net/minecraftforge/fmlloader/1.20.1-47.4.0/fmlloader-1.20.1-47.4.0.jar",
     "d17c218af5c62fa4928019614aa8a5075279f8545efe21325baf46b80f4a5ac9"),
    (FORGE, "net/minecraftforge/forgespi/7.0.1/forgespi-7.0.1.jar",
     "2298eaba25d066afd9b329de7f75e7bf78ef47f3045e6ecb0e40428d875e4b84"),
]
NEO_API = [
    (NEO, "net/neoforged/fancymodloader/loader/4.0.43/loader-4.0.43.jar",
     "ba406038d0ce8242391bb23b9974648748d217b67332c0db620fcabf50edbc37"),
    (NEO, "cpw/mods/securejarhandler/3.0.8/securejarhandler-3.0.8.jar",
     "945c63d6deafc821616b0380c23867d9b8c2852438f8a6df72732ab933fc587d"),
]


def dependency(cache, upstream, relative, digest):
    repo = Path(os.environ.get("CHULCH_MAVEN_REPO", Path.home() / ".m2/repository"))
    dest = cache / Path(relative).name
    for path in (repo / relative, dest):
        if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == digest:
            return path
    failures = []
    for base in (MIRROR, upstream):
        url = f"{base}/{relative}"
        try:
            with urllib.request.urlopen(url, timeout=30) as response:
                data = response.read()
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError("SHA-256 mismatch")
            dest.write_bytes(data)
            return dest
        except (OSError, ValueError, http.client.HTTPException) as error:
            failures.append(f"{url}: {error}")
    raise SystemExit("\n".join(failures))


def compile_jar(out, name, flags, sources, manifest, service=None):
    home = os.environ.get("JAVA_HOME")
    javac = str(Path(home) / "bin/javac") if home else "javac"
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        classes = Path(tmp) / "classes"
        classes.mkdir()
        subprocess.run([javac, "-encoding", "UTF-8", "-g:none", "-proc:none", *flags,
                        "-d", classes, *sources], check=True)
        entries = {"META-INF/MANIFEST.MF": ("Manifest-Version: 1.0\r\n" + manifest + "\r\n").encode()}
        if service:
            interface, provider = service
            entries["META-INF/services/" + interface] = (provider + "\n").encode()
        for path in classes.rglob("*.class"):
            entries[path.relative_to(classes).as_posix()] = path.read_bytes()
        jar = Path(tmp) / name
        with zipfile.ZipFile(jar, "w") as archive:
            for path, data in sorted(entries.items()):
                archive.writestr(zipfile.ZipInfo(path), data)
        os.replace(jar, out / name)


def main(out):
    cache = out / "maven"
    cache.mkdir(parents=True, exist_ok=True)
    for loader, release, api, interface in (
        ("Forge", "17", FORGE_API, "net.minecraftforge.forgespi.locating.IModLocator"),
        ("NeoForge", "21", NEO_API, "net.neoforged.neoforgespi.locating.IModFileCandidateLocator"),
    ):
        cp = os.pathsep.join(str(dependency(cache, *item)) for item in api)
        provider = loader + "Locator"
        compile_jar(out, loader.lower() + ".jar", ["--release", release, "-cp", cp],
                    [SOURCE / "discovery/SharedJars.java", SOURCE / "discovery" / (provider + ".java")],
                    "Automatic-Module-Name: chulch.discovery\r\nFMLModType: LIBRARY\r\n",
                    (interface, "chulch.discovery." + provider))
    compile_jar(out, "chulch-packs.jar", ["-source", "17", "-target", "17", "--add-exports",
                "java.base/jdk.internal.org.objectweb.asm=ALL-UNNAMED"], sorted((SOURCE / "packs").glob("*.java")),
                "Premain-Class: chulch.packs.PackAgent\r\nBoot-Class-Path: chulch-packs.jar\r\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
