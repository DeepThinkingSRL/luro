import json
from pathlib import Path
import tempfile
import unittest

import luro_import as bridge


class ImportTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root / 'luro.toml').touch()
        self.source = Path(__file__).resolve().parents[1] / 'crates/luro-render/assets/altar.glb'

    def test_character(self):
        path = bridge.install(self.root, 'actor', self.source, 'mpfb')
        manifest = json.loads(path.read_text())
        self.assertEqual(manifest['kind'], 'character')
        self.assertEqual((self.root / manifest['mesh']).read_bytes(), self.source.read_bytes())
        with self.assertRaises(FileExistsError):
            bridge.install(self.root, 'actor', self.source, 'mpfb')

    def test_bad_input(self):
        bad = self.root / 'bad.glb'
        bad.write_bytes(b'not glTF')
        with self.assertRaises(ValueError):
            bridge.install(self.root, 'prop', bad, 'bob')
        with self.assertRaises(ValueError):
            bridge.install(self.root, '../escape', self.source, 'bob')
        self.assertFalse((self.root / 'assets').exists())

    def test_prop(self):
        path = bridge.install(self.root, 'tree', self.source, 'bob')
        data = json.loads(path.read_text())
        self.assertEqual(data['pieces'][0]['mesh'], 'assets/models/tree.glb')
        self.assertEqual(data['kind'], 'environment_set')
