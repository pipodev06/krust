"""Firma el instalador que generó GitHub Actions y lo publica como versión en GitHub.

Uso: python instalador/publicar.py 0.2.0 [archivo con las novedades]

Antes hay que subir la etiqueta v0.2.0; si el flujo «Instalador» no terminó, lo espera. Solo firma si
GitHub certifica que el archivo salió de ese flujo y de esa etiqueta. Necesita `gh` con la sesión
iniciada y `rsign` (cargo install rsign2). La llave privada se lee de
~/.krust/krust.key, o de donde indique KRUST_LLAVE, y nunca sale de este equipo.
"""

import contextlib
import getpass
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

CARPETA = Path(__file__).resolve().parent
REPOSITORIO = "pipodev06/krust"


def leer(*orden: str) -> str:
    return subprocess.run(
        orden, check=True, capture_output=True, encoding="utf-8"
    ).stdout.strip()


def pedir_clave(pregunta: str) -> str:
    """Pide la contraseña mostrando un asterisco por letra (con Python 3.14 o posterior)."""
    if sys.version_info >= (3, 14):
        return getpass.getpass(pregunta, echo_char="*")
    return getpass.getpass(pregunta)


def firmar(orden: list[str]) -> bool:
    """Ejecuta `rsign`. La contraseña se pide aquí, porque él no muestra lo que se escribe.

    `rsign` solo la lee del teclado: se le deja escrita en la terminal. Así no pasa por la línea de
    comandos, que otros programas pueden ver.
    """
    clave = pedir_clave("Contraseña de la llave: ")
    return (firmar_en_windows if os.name == "nt" else firmar_en_unix)(orden, clave)


def firmar_en_unix(orden: list[str], clave: str) -> bool:
    """Le da a `rsign` una terminal propia y escribe en ella."""
    import pty
    import termios

    hijo, terminal = pty.fork()
    if hijo == 0:
        try:
            os.execvp(orden[0], orden)
        finally:
            os._exit(127)
    # Sin eco: lo escrito volvería en la salida.
    modo = termios.tcgetattr(terminal)
    modo[3] &= ~termios.ECHO
    termios.tcsetattr(terminal, termios.TCSANOW, modo)
    os.write(terminal, f"{clave}\n".encode())
    salida = b""
    # En Linux, leer una terminal que ya se cerró da un error en vez del final.
    with contextlib.suppress(OSError):
        while trozo := os.read(terminal, 4096):
            salida += trozo
    os.close(terminal)
    print(salida.decode(errors="replace").replace("Password: ", "").strip())
    return os.waitstatus_to_exitcode(os.waitpid(hijo, 0)[1]) == 0


def firmar_en_windows(orden: list[str], clave: str) -> bool:
    """Deja la contraseña en la consola, como si se hubiera escrito."""
    import ctypes
    from ctypes import wintypes

    class Tecla(ctypes.Structure):
        """`INPUT_RECORD` con un `KEY_EVENT_RECORD`."""

        _fields_ = [
            ("tipo", wintypes.WORD),
            ("pulsada", wintypes.BOOL),
            ("veces", wintypes.WORD),
            ("tecla", wintypes.WORD),
            ("codigo", wintypes.WORD),
            ("letra", wintypes.WORD),
            ("control", wintypes.DWORD),
        ]

    unidades = memoryview(f"{clave}\r".encode("utf-16-le")).cast("H")
    teclas = (Tecla * len(unidades))(*(Tecla(1, 1, 1, 0, 0, u, 0) for u in unidades))
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.CreateFileW.restype = wintypes.HANDLE
    leer_y_escribir, compartir, existente = 0xC0000000, 3, 3
    consola = wintypes.HANDLE(
        kernel32.CreateFileW(
            "CONIN$", leer_y_escribir, compartir, None, existente, 0, None
        )
    )
    try:
        escritas = wintypes.DWORD()
        if not kernel32.WriteConsoleInputW(
            consola, teclas, len(teclas), ctypes.byref(escritas)
        ):
            raise ctypes.WinError(ctypes.get_last_error())
        return subprocess.run(orden, check=False).returncode == 0
    finally:
        # Si `rsign` no llegó a leerla, no debe quedar escrita para lo que venga después.
        kernel32.FlushConsoleInputBuffer(consola)
        kernel32.CloseHandle(consola)


def esperar_instalador(etiqueta: str, espera: float = 90) -> str | None:
    """El flujo que generó el instalador de esa etiqueta, cuando termine bien.

    Recién subida la etiqueta, GitHub tarda unos segundos en crear el flujo: se le da `espera`.
    """
    limite = time.monotonic() + espera
    while True:
        flujos = json.loads(
            leer(
                *["gh", "run", "list", "--repo", REPOSITORIO],
                *["--workflow", "instalador.yml", "--branch", etiqueta, "--limit", "1"],
                *["--json", "databaseId,status,conclusion"],
            )
        )
        if flujos:
            break
        if time.monotonic() >= limite:
            return None
        time.sleep(5)
    flujo = str(flujos[0]["databaseId"])
    if flujos[0]["status"] == "completed":
        return flujo if flujos[0]["conclusion"] == "success" else None
    print("GitHub está generando el instalador (unos 6 minutos)…", flush=True)
    seguido = subprocess.run(
        ["gh", "run", "watch", flujo, "--repo", REPOSITORIO]
        + ["--exit-status", "--interval", "15"],
        check=False,
    )
    return flujo if seguido.returncode == 0 else None


def main() -> int:
    if len(sys.argv) not in (2, 3) or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        print(__doc__, file=sys.stderr)
        return 1
    version, etiqueta = sys.argv[1], f"v{sys.argv[1]}"
    novedades = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    privada = Path(os.environ.get("KRUST_LLAVE", Path.home() / ".krust" / "krust.key"))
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

    flujo = esperar_instalador(etiqueta)
    if flujo is None:
        print(f"No hay un instalador terminado para {etiqueta}.", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory() as temporal:
        subprocess.run(
            ["gh", "run", "download", flujo]
            + ["--repo", REPOSITORIO, "--name", "instalador", "--dir", temporal],
            check=True,
        )
        # Krust exige que el nombre del instalador vaya dentro de la firma.
        nombre = f"krust-{version}-instalador.exe"
        instalador = Path(temporal) / nombre
        firma = Path(temporal) / f"{nombre}.minisig"
        origen = subprocess.run(
            ["gh", "attestation", "verify", str(instalador), "--repo", REPOSITORIO]
            + ["--signer-workflow", f"{REPOSITORIO}/.github/workflows/instalador.yml"]
            + ["--source-ref", f"refs/tags/{etiqueta}", "--deny-self-hosted-runners"],
            check=False,
        )
        if origen.returncode != 0:
            print(
                "GitHub no certifica el origen del instalador: no se firmó.",
                file=sys.stderr,
            )
            return 1
        orden = ["rsign", "sign", "-s", str(privada), "-t", nombre]
        if not firmar([*orden, "-x", str(firma), str(instalador)]):
            print("No se pudo firmar: revisa la contraseña.", file=sys.stderr)
            return 1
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
