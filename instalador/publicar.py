"""Firma el instalador que generó GitHub Actions y lo publica como versión en GitHub.

Uso: python instalador/publicar.py 0.2.0 [archivo con las novedades]

Antes hay que subir la etiqueta v0.2.0 y esperar a que termine el flujo «Instalador». Necesita `gh`
con la sesión iniciada y `rsign` (cargo install rsign2). La llave privada se lee de
~/.krust/llave-privada.key, o de donde indique KRUST_LLAVE, y nunca sale de este equipo.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

CARPETA = Path(__file__).resolve().parent
REPOSITORIO = "pipodev06/krust"


def leer(*orden: str) -> str:
    return subprocess.run(
        orden, check=True, capture_output=True, encoding="utf-8"
    ).stdout.strip()


def main() -> int:
    if len(sys.argv) not in (2, 3) or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        print(__doc__, file=sys.stderr)
        return 1
    version, etiqueta = sys.argv[1], f"v{sys.argv[1]}"
    novedades = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    privada = Path(
        os.environ.get("KRUST_LLAVE", Path.home() / ".krust" / "llave-privada.key")
    )
    publica = (CARPETA / "llave-publica.txt").read_text(encoding="utf-8").strip()
    faltan = [
        aviso
        for falta, aviso in [
            (shutil.which("gh") is None, "Falta gh: https://cli.github.com"),
            (shutil.which("rsign") is None, "Falta rsign: cargo install rsign2"),
            (not privada.is_file(), f"No está la llave privada en {privada}"),
            (not publica, "instalador/llave-publica.txt está vacío"),
            (novedades and not novedades.is_file(), f"No existe {novedades}"),
        ]
        if falta
    ]
    if faltan:
        print("\n".join(faltan), file=sys.stderr)
        return 1

    flujos = json.loads(
        leer(
            *[
                "gh",
                "run",
                "list",
                "--repo",
                REPOSITORIO,
                "--workflow",
                "instalador.yml",
            ],
            *["--branch", etiqueta, "--status", "success", "--limit", "1"],
            *["--json", "databaseId"],
        )
    )
    if not flujos:
        print(f"No hay un instalador terminado para {etiqueta}.", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory() as temporal:
        subprocess.run(
            ["gh", "run", "download", str(flujos[0]["databaseId"])]
            + ["--repo", REPOSITORIO, "--name", "instalador", "--dir", temporal],
            check=True,
        )
        # Krust exige que el nombre del instalador vaya dentro de la firma.
        nombre = f"krust-{version}-instalador.exe"
        instalador = Path(temporal) / nombre
        firma = Path(temporal) / f"{nombre}.minisig"
        subprocess.run(
            ["rsign", "sign", "-s", str(privada), "-t", nombre]
            + ["-x", str(firma), str(instalador)],
            check=True,
        )
        subprocess.run(
            ["rsign", "verify", "-P", publica, "-x", str(firma), str(instalador)],
            check=True,
        )
        pregunta = f"Se publicará {nombre} en {REPOSITORIO}, a la vista de todos. ¿Seguir? (s/n) "
        if input(pregunta).strip().lower() != "s":
            print("No se publicó nada.")
            return 1
        notas = (
            ["--notes-file", str(novedades)]
            if novedades
            else ["--notes", f"Krust {version}"]
        )
        subprocess.run(
            ["gh", "release", "create", etiqueta, str(instalador), str(firma)]
            + ["--repo", REPOSITORIO, "--verify-tag"]
            + ["--title", f"Krust {version}", *notas],
            check=True,
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
