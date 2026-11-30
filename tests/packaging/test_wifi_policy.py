"""Exercise the installed polkit rule without installing it or requesting privileges."""
import itertools
import json
from pathlib import Path
import shutil
import subprocess
import unittest


@unittest.skipUnless(shutil.which("node"), "Node is needed to evaluate the polkit JavaScript")
class WifiPolicyTests(unittest.TestCase):
    def test_only_the_wifi_helper_is_allowed_for_a_local_active_wheel_user(self):
        installer = (Path(__file__).parents[2] / "packaging/linux/nexusos-install.sh").read_text()
        rule = installer.split("cat > '$WIFI_RULE' <<'RULE'\n", 1)[1].split("\nRULE", 1)[0]
        helper = "/usr/local/libexec/nexusos-wifi-powersave"
        canonical = "/var/usrlocal/libexec/nexusos-wifi-powersave"
        rule = rule.replace("$WIFI_HELPER", helper)
        cases = []
        for program in [helper, canonical, "/bin/sh", canonical + "-other"]:
            for wheel, local, active in itertools.product([False, True], repeat=3):
                cases.append(dict(program=program, wheel=wheel, local=local, active=active,
                                  action_id="org.freedesktop.policykit.exec"))
        cases.append(dict(program=canonical, wheel=True, local=True, active=True,
                          action_id="another.action"))
        runner = """
const fs = require('fs');
const input = JSON.parse(fs.readFileSync(0, 'utf8'));
let callback;
const polkit = { addRule: f => { callback = f; }, Result: { YES: 'yes' } };
eval(input.rule);
const result = input.cases.map(c => callback(
  { id: c.action_id, lookup: key => key === 'program' ? c.program : undefined },
  { local: c.local, active: c.active, isInGroup: g => g === 'wheel' && c.wheel }
) === 'yes');
process.stdout.write(JSON.stringify(result));
"""
        result = subprocess.run([shutil.which("node"), "-e", runner],
                                input=json.dumps(dict(rule=rule, cases=cases)),
                                text=True, capture_output=True, check=True)
        outcomes = json.loads(result.stdout)
        for case, allowed in zip(cases, outcomes):
            expected = (case["program"] in [helper, canonical] and case["wheel"]
                        and case["local"] and case["active"]
                        and case["action_id"] == "org.freedesktop.policykit.exec")
            self.assertEqual(allowed, expected, case)


if __name__ == "__main__":
    unittest.main()
