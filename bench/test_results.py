import unittest
from results import validate


class Campaign(unittest.TestCase):
    def test_duplicate_cannot_replace_missing_case(self):
        row = dict(case='a', cpp='pass', rust='pass')
        with self.assertRaises(ValueError):
            validate('power', ['a', 'b'], [row, row])

    def test_directional_case_includes_duration(self):
        row = dict(source='0', destination='1', first='0', hold_ms='350')
        with self.assertRaises(ValueError):
            validate('network/outages', ['0-1-0-3100'], [row])
