#!/usr/bin/env python3
"""Prints the licenses of the libraries that are in the programs, whose texts
have to come with them. Run by build.sh, in the folder of the repository.

It fails if a library comes without a text: then somebody has to look.
"""

import json
import os
import pathlib
import re
import subprocess
import sys

CARGO = os.environ.get('CARGO', 'cargo')
TARGET = 'aarch64-apple-darwin'
LINE = '=' * 78
TEXTS = re.compile(r'(licen[cs]e|copying|copyright|notice)', re.IGNORECASE)

MIT = """\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def libraries():
    """The name, version, license and folder of each."""
    # The tree knows what ends up in the programs, the metadata where it is.
    tree = run(CARGO, 'tree', '--locked', '--workspace', '--target', TARGET,
               '--edges', 'normal,no-proc-macro', '--prefix', 'none', '--format', '{p}')
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    metadata = json.loads(run(CARGO, 'metadata', '--locked', '--format-version', '1'))
    for package in metadata['packages']:
        if (package['name'], 'v' + package['version']) in used and package['source']:
            folder = pathlib.Path(package['manifest_path']).parent
            yield package['name'], package['version'], package['license'], folder


def texts(license, folder):
    files = sorted(f for f in folder.iterdir() if f.is_file() and TEXTS.match(f.name))
    # Where there is a choice, the shortest.
    choice = re.split(r' OR |/', license)
    for name, ending in ('MIT', '-MIT'), ('BSL-1.0', '-BOOST'):
        chosen = [f for f in files if f.stem.upper().endswith(ending)]
        if chosen and name in choice:
            files = chosen
            break
    return '\n\n'.join(f.read_text(encoding='utf-8').strip() for f in files)


def split(text):
    """Who holds the copyright, and the rest, if it is the MIT license."""
    start = text.find('Permission is hereby granted')
    if start < 0 or words(text[start:]) != words(MIT):
        return None
    lines = (line.strip() for line in text[:start].splitlines())
    return [line for line in lines if line and not re.fullmatch(r'(The )?MIT License( \(MIT\))?:?', line)]


def words(text):
    return re.findall(r'[a-z]+', text.lower())


def main():
    mit, others = [], {}
    for name, version, license, folder in sorted(libraries()):
        text = texts(license, folder)
        if not text:
            sys.exit(f'{name} {version} ({license}) comes without its license')
        holders = split(text)
        if holders is None:
            others.setdefault(text, []).append(f'{name} {version} ({license})')
        else:
            mit.append(f'{name} {version}\n' + ''.join(f'    {line}\n' for line in holders))
    if not mit:
        sys.exit('no libraries found')
    version = run('rustc', '--version').split()[1]
    mit.append(f"Rust's standard library {version}\n"
               '    Copyright (c) The Rust Project Developers\n'
               f'    Its parts: https://github.com/rust-lang/rust/blob/{version}/COPYRIGHT\n')

    print('spud and spud-top contain libraries by other people. These are under the\n'
          'MIT license, which is below them:\n')
    print(''.join(mit))
    print(MIT)
    for text, names in others.items():
        print(f'\n{LINE}\n' + '\n'.join(names) + f'\n{LINE}\n\n{text}')


main()
