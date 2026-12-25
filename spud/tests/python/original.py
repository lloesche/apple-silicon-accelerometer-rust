"""Finds macimu, whose own functions check spud's memory: next to this
project's folder, or where MACIMU says."""

import os
import sys

FOLDER = os.environ.get('MACIMU') or os.path.join(
    os.path.dirname(os.path.abspath(__file__)), '../../../../apple-silicon-accelerometer')

# The file by itself: the package around it is not needed.
sys.path.append(os.path.join(FOLDER, 'macimu'))
try:
    import _spu as spu
except ImportError:
    sys.exit(f'macimu is not in {os.path.normpath(FOLDER)}: see the notes in README.md')
