"""Build the standalone Windows x64 OCR worker with CMake, Ninja and MinGW-w64.

The same toolchain works on macOS and Windows. Source downloads and compilation
are packaging steps only. No external DLL, Python or network is needed at runtime.
"""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

# Upstream repository, release tag, SHA-256 of the GitHub source archive,
# license in that archive, and CMake options. Only PNG images reach the worker.
SOURCES = [
    ("madler/zlib", "v1.4",
     "4331355048e286908260fdbeaa0b8cf75ceaf2907c75855a093a6487c7032aaa",
     "LICENSE", ["ZLIB_BUILD_SHARED=OFF", "ZLIB_BUILD_TESTING=OFF"]),
    ("pnggroup/libpng", "v1.6.59",
     "2540302a1844ad2b2b501977abecfa850f265f97b78f065a712ab4074a89f5b5",
     "LICENSE", ["PNG_SHARED=OFF", "PNG_TESTS=OFF", "PNG_TOOLS=OFF"]),
    ("DanBloomberg/leptonica", "1.87.0",
     "fa2b40c5caea96d1bb93a97486262aed8731b69ce25a84a6bf5d25323e33f631",
     "leptonica-license.txt", ["SW_BUILD=OFF", "STRICT_CONF=ON",
         "ENABLE_GIF=OFF", "ENABLE_JPEG=OFF", "ENABLE_TIFF=OFF",
         "ENABLE_WEBP=OFF", "ENABLE_OPENJPEG=OFF"]),
    ("tesseract-ocr/tesseract", "5.5.6",
     "0344a7f4dee60cb59aa3898537db71e704657e7ed5d1ab3d4abf21f15c8a6cdd",
     "LICENSE", ["BUILD_TRAINING_TOOLS=OFF", "GRAPHICS_DISABLED=ON",
         "DISABLE_ARCHIVE=ON", "DISABLE_CURL=ON", "DISABLE_TIFF=ON",
         # Debug fonts are stored as TIFF files in Leptonica.
         "CMAKE_CXX_FLAGS=-DTESSERACT_DISABLE_DEBUG_FONTS",
         # Cannot run the TIFF support probe when cross-compiling.
         "LEPT_TIFF_RESULT=1"]),
]
SCRIPT = Path(__file__).resolve()
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", SCRIPT.parents[1] / "src-tauri/target")).resolve()
CACHE = TARGET / "windows-ocr-build"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def unpack(repo, tag, checksum, work):
    name = repo.split("/")[-1]
    archive = CACHE / f"{name}-{tag}.tar.gz"
    if not archive.exists() or digest(archive) != checksum:
        url = f"https://codeload.github.com/{repo}/tar.gz/refs/tags/{tag}"
        subprocess.run(["curl", "--proto", "=https", "-fsSL", "--retry", "3",
                        "--max-time", "240", "-o", archive, url], check=True)
    if digest(archive) != checksum:
        raise RuntimeError(f"Unexpected SHA-256 for {archive}")
    with tarfile.open(archive) as source:
        source.extractall(work, filter="data")
    return work / f"{name}-{tag.removeprefix('v')}"


def build(work, output):
    # GitHub Windows images may expose the native MinGW toolchain unprefixed.
    cross = "x86_64-w64-mingw32-"
    tool = cross if shutil.which(cross + "gcc") else ""
    if subprocess.check_output([tool + "gcc", "-dumpmachine"]).strip() != b"x86_64-w64-mingw32":
        raise RuntimeError("Windows x64 OCR requires an x86_64-w64-mingw32 toolchain")
    # MSYS2 UCRT64 can ship prefixed gcc alongside an unprefixed objdump.
    objdump = shutil.which(cross + "objdump") or shutil.which("objdump")
    if not objdump:
        raise RuntimeError("Windows OCR needs MinGW-w64 binutils (objdump) on PATH")
    prefix = (work / "prefix").as_posix()
    options = [
        "CMAKE_SYSTEM_NAME=Windows", "CMAKE_SYSTEM_PROCESSOR=x86_64",
        f"CMAKE_C_COMPILER={tool}gcc", f"CMAKE_CXX_COMPILER={tool}g++",
        f"CMAKE_RC_COMPILER={tool}windres", f"CMAKE_INSTALL_PREFIX={prefix}",
        f"CMAKE_PREFIX_PATH={prefix}", "CMAKE_DISABLE_FIND_PACKAGE_PkgConfig=ON",
        "BUILD_SHARED_LIBS=OFF", "CMAKE_BUILD_TYPE=Release",
        "CMAKE_C_FLAGS_RELEASE=-O2 -DNDEBUG", "CMAKE_CXX_FLAGS_RELEASE=-O2 -DNDEBUG",
        "CMAKE_EXE_LINKER_FLAGS=-static -s -Wl,--no-insert-timestamp",
    ]
    jobs = os.environ.get("CMAKE_BUILD_PARALLEL_LEVEL", str(min(6, os.cpu_count() or 2)))
    for repo, tag, checksum, license_file, flags in SOURCES:
        name = repo.split("/")[-1]
        src = unpack(repo, tag, checksum, work)
        build_dir = work / "build" / name
        args = options + flags
        if name in ("libpng", "leptonica"):
            args.append(f"ZLIB_LIBRARY={prefix}/lib/libzs.a")
        subprocess.run(["cmake", "-G", "Ninja", "-S", src, "-B", build_dir,
                        *("-D" + opt for opt in args)], check=True)
        target = "tesseract" if name == "tesseract" else "install"
        subprocess.run(["cmake", "--build", build_dir, "--parallel", jobs,
                        "--target", target], check=True)
        shutil.copyfile(src / license_file, output / "licenses" / f"{name}-{tag}.txt")

    exe = work / "build/tesseract/bin/tesseract.exe"
    imports = subprocess.check_output([objdump, "-p", exe], text=True, errors="replace",
                                      env={**os.environ, "LC_ALL": "C"})
    dlls = re.findall(r"DLL Name:\s+(\S+)", imports.lower(), re.IGNORECASE)
    if "kernel32.dll" not in dlls or any(not d.startswith("api-ms-win-") and d not in
            {"kernel32.dll", "msvcrt.dll", "ucrtbase.dll", "user32.dll", "gdi32.dll", "ws2_32.dll"}
            for d in dlls):
        raise RuntimeError(f"Unexpected OCR dependencies: {dlls}")
    shutil.copy2(exe, output / "tesseract.exe")


def main():
    output = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else TARGET / "windows-ocr"
    licenses = output / "licenses"
    licenses.mkdir(parents=True, exist_ok=True)
    CACHE.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(SCRIPT.parent / "windows-ocr/mingw-w64.txt", licenses / "mingw-w64.txt")
    stamp = CACHE / "engine.sha256"
    files = [SCRIPT, output / "tesseract.exe"] + [
        licenses / f"{repo.split('/')[-1]}-{tag}.txt" for repo, tag, *_ in SOURCES
    ]
    if (stamp.exists() and all(path.is_file() for path in files)
            and stamp.read_text().splitlines() == [digest(p) for p in files]):
        print("Windows x64 OCR worker is up to date.")
        return
    with tempfile.TemporaryDirectory(prefix="ggg-ocr-") as temp:
        build(Path(temp), output)
    stamp.write_text("".join(digest(p) + "\n" for p in files))


if __name__ == "__main__":
    main()
