"""Python-version portability gate (node pack issue #106 class of bug).

The DaSiWa node pack 0.5.73 shipped a docstring with a UTF-16 surrogate-pair escape; Python
3.10-3.12 compile it, 3.13+ refuse it and the whole pack failed to import. DEAS embeds its own
Python adapters/workers (``src-tauri/src/*.py`` via ``include_str!``) that run on the owned
backend's managed Python, so the same mistake there breaks a backend start or a worker.

``tools/check_python_portability.py`` inspects parsed literals/imports, so it catches this with
ANY interpreter; CI also runs it on 3.12-3.14 (``python-compat`` job in verify.yml).
"""
import os
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools'))
import check_python_portability as gate  # noqa: E402

SOURCE_ROOTS = [ROOT / 'src-tauri', ROOT / 'tools', ROOT / 'scripts']
NODEPACK_MIN = (3, 10)  # the node pack's own floor (Stability Matrix ships 3.10)


def managed_python_pins():
    """Every managed-Python version DEAS creates environments with (install.rs and runtimes)."""
    pins = set()
    for name in ('install.rs', 'analysis.rs', 'analysis_convert.rs', 'audio_runtime.rs'):
        text = (ROOT / 'src-tauri' / 'src' / name).read_text(encoding='utf-8')
        pins.update(re.findall(r'"--no-bin",\s*"(3\.\d+)"', text))
        pins.update(re.findall(r'"--python",\s*"(3\.\d+)"', text))
    return pins


def managed_floor():
    pins = managed_python_pins()
    return min(tuple(int(p) for p in v.split('.')) for v in pins)


class PythonPortabilityTests(unittest.TestCase):
    def test_managed_python_pin_is_known(self):
        # If this fails, the pin moved: update the CI python-compat matrix and this floor.
        self.assertEqual(managed_python_pins(), {'3.12'})

    def test_deas_python_sources_are_portable(self):
        count, findings = gate.check_tree([str(p) for p in SOURCE_ROOTS if p.is_dir()], managed_floor())
        self.assertGreater(count, 50, 'gate scanned suspiciously few files')
        self.assertEqual(findings, [])

    def test_issue_106_surrogate_docstring_is_refused_on_any_interpreter(self):
        src = b'"""Article *"R.I.P. SeedVR2 \\ud83e\\udee6 LC Relay VSR"*."""\n'
        findings = gate.check_source('relay_vsr_memory_saver.py', src)
        self.assertTrue(any('lone surrogate' in f for f in findings), findings)

    def test_literal_emoji_and_astral_escape_are_accepted(self):
        src = '"""\\U0001faa6 and \U0001FAA6."""\n'.encode('utf-8')
        self.assertEqual(gate.check_source('ok.py', src), [])

    def test_unguarded_removed_stdlib_import_is_refused(self):
        findings = gate.check_source('a.py', b'import imghdr\n')
        self.assertTrue(any('imghdr' in f for f in findings), findings)
        guarded = b'try:\n    import imghdr\nexcept ImportError:\n    imghdr = None\n'
        self.assertEqual(gate.check_source('b.py', guarded), [])

    def test_installed_node_pack_is_portable(self):
        # DEAS installs the pack from its main branch; a non-portable pack fails every backend
        # whose Python differs from the one the pack's CI ran. Local dev: sibling checkout.
        pack = Path(os.environ.get('DASIWA_NODEPACK', ROOT.parent / 'ComfyUI-DaSiWa-Nodes'))
        if not (pack / 'pyproject.toml').is_file():
            self.skipTest('node pack checkout not available (set DASIWA_NODEPACK)')
        _count, findings = gate.check_tree([str(pack)], NODEPACK_MIN, exclude=[str(pack / '.github')])
        self.assertEqual(findings, [])


if __name__ == '__main__':
    unittest.main()
