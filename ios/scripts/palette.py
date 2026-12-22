#!/usr/bin/env python3
"""Reads the colours from the web app's CSS, like android/ and desktop/ do.

    python3 -I ios/scripts/palette.py app/src/index.css <Palette.swift>
"""

import re
import sys


def colours(css, selector):
    """`#RRGGBB` and `#RRGGBBAA`, always written with the alpha at the end."""
    start = css.index(f"\n{selector} {{")
    block = css[start : css.index("\n}", start)]
    found = re.findall(r"--([a-z0-9-]+): #([0-9A-Fa-f]{6})([0-9A-Fa-f]{2})?;", block)
    return {name: f"0x{rgb}{alpha or 'FF'}" for name, rgb, alpha in found}


def swift_name(token):
    first, *rest = token.split("-")
    return first + "".join(part.capitalize() for part in rest)


def main():
    source, output = sys.argv[1:]
    with open(source, encoding="utf-8") as file:
        css = file.read()
    light, dark = colours(css, ":root"), colours(css, ".dark")
    names = sorted(light.keys() & dark.keys())
    if not {"background", "primary"} <= set(names):
        sys.exit(f"palette.py: no palette found in {source}")
    lines = [f"    static let {swift_name(name)} = Color(light: {light[name]}, dark: {dark[name]})" for name in names]
    with open(output, "w", encoding="utf-8") as file:
        file.write("\n".join(["import SwiftUI", "", "enum Palette {", *lines, "}", ""]))


if __name__ == "__main__":
    main()
