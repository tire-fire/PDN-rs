"""Extract the board's exact control-flow expressions, failing on source drift."""
from pathlib import Path
import sys

main = Path(sys.argv[1]).read_text()
dest = Path(sys.argv[2])
start = main.index("        if trial {\n")
end = main.index("        pdn_link::service::drive(", start)
(dest / "confirm.rs").write_text(main[start:end])
start = main.index("            if !playing && reg.accepts_firmware(trial)")
end = main.index("\n            } else {\n                node.receive", start)
(dest / "receive.rs").write_text(main[start:end] + "\n            }\n")
for expected in ("watchdog.enable()", "MwdtStageAction::ResetSystem", "Duration::from_millis(30_000)"):
    assert expected in main, expected
