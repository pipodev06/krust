"""Compila Krust y genera su instalador de Windows en instalador/salida/."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

CARPETA = Path(__file__).resolve().parent
RAIZ = CARPETA.parent


def buscar_iscc() -> str | None:
    """Compilador de Inno Setup 6: en el PATH o donde lo deja su instalador."""
    if encontrado := shutil.which("iscc"):
        return encontrado
    bases = [
        Path(os.environ.get("LOCALAPPDATA", "")) / "Programs",
        Path(os.environ.get("ProgramFiles(x86)", "")),
        Path(os.environ.get("ProgramFiles", "")),
    ]
    rutas = (base / "Inno Setup 6" / "ISCC.exe" for base in bases)
    return next((str(ruta) for ruta in rutas if ruta.is_file()), None)


def main() -> int:
    if sys.platform != "win32":
        print("El instalador solo se genera en Windows.", file=sys.stderr)
        return 1
    iscc = buscar_iscc()
    if iscc is None:
        print("Falta Inno Setup 6: https://jrsoftware.org/isdl.php", file=sys.stderr)
        return 1

    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=RAIZ, check=True)
    salida = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=RAIZ,
        check=True,
        capture_output=True,
        encoding="utf-8",
    ).stdout
    datos = json.loads(salida)
    version = datos["packages"][0]["version"]
    ejecutable = Path(datos["target_directory"]) / "release" / "krust.exe"

    subprocess.run(
        [
            iscc,
            "/Qp",
            f"/DVersion={version}",
            f"/DEjecutable={ejecutable}",
            str(CARPETA / "krust.iss"),
        ],
        check=True,
    )
    instalador = CARPETA / "salida" / f"krust-{version}-instalador.exe"
    suma = hashlib.sha256(instalador.read_bytes()).hexdigest()
    print(f"{instalador}\nSHA-256: {suma}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
