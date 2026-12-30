#!/usr/bin/env python3
"""Crea LICENCIAS-DE-TERCEROS.md con las licencias de lo que va dentro de los .exe.

Uso, desde la raíz del proyecto:  python herramientas/licencias.py
Hay que repetirlo cuando cambian las dependencias.
"""
import json
import os
import pathlib
import subprocess

RAIZ = pathlib.Path(__file__).resolve().parent.parent
OBJETIVO = "x86_64-pc-windows-msvc"

m = json.loads(subprocess.run(
    [os.environ.get("CARGO", "cargo"), "metadata", "--format-version", "1", "--locked", "--filter-platform", OBJETIVO],
    cwd=RAIZ, check=True, capture_output=True, encoding="utf-8").stdout)
paquetes = {p["id"]: p for p in m["packages"]}
nodos = {n["id"]: n for n in m["resolve"]["nodes"]}

# Solo dependencias normales: las de compilación y prueba no llegan al programa.
vistos, cola = set(), list(m["workspace_members"])
while cola:
    i = cola.pop()
    if i in vistos:
        continue
    vistos.add(i)
    if any("proc-macro" in t["kind"] for t in paquetes[i]["targets"]):
        continue
    cola += [d["pkg"] for d in nodos[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

textos, tabla, faltan = {}, [], []
for i in sorted(vistos - set(m["workspace_members"]), key=lambda i: (paquetes[i]["name"], paquetes[i]["version"])):
    p = paquetes[i]
    nombre = f'{p["name"]} {p["version"]}'
    tabla.append(f'| {p["name"]} | {p["version"]} | {p["license"] or "ver texto"} | {p["repository"] or ""} |')
    d = pathlib.Path(p["manifest_path"]).parent
    archivos = [f for f in d.iterdir() if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"))]
    if p["name"] == "epaint_default_fonts":
        archivos += (d / "fonts").glob("*.txt")
    if not archivos:
        faltan.append(f'{nombre} ({", ".join(a.split(" <")[0] for a in p["authors"]) or "sus autores"})')
    for f in sorted(archivos):
        t = "\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())
        textos.setdefault(t, []).append(f"{nombre} ({f.name})")

s = ["# Licencias de terceros", "",
     "Kratos usa estas bibliotecas de código abierto. Este archivo lo crea `herramientas/licencias.py`.", "",
     "También incluye la biblioteca estándar de Rust (MIT o Apache-2.0) y SQLite, que es de dominio público.", "",
     "| Biblioteca | Versión | Licencia | Código |", "|---|---|---|---|", *tabla, ""]
if faltan:
    s += ["Estas no traen el texto de su licencia en el paquete; vale la que indica la tabla: " + ", ".join(faltan) + ".", ""]
s += ["## Textos", ""]
for t, quien in textos.items():
    s += ["### " + ", ".join(quien), "", "````text", t, "````", ""]
(RAIZ / "LICENCIAS-DE-TERCEROS.md").write_text("\n".join(s), "utf-8", newline="\n")
print(f"{len(tabla)} bibliotecas, {len(textos)} textos, {len(faltan)} sin texto propio")
