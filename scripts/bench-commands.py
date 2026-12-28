"""Compile database for the native C++ case drivers after bench/run.sh."""
import json
from pathlib import Path

root = Path.cwd()
cli = Path("bench/cli-src")
field = Path("bench/field3")
pdn = cli / "reference/pdn"
deps = cli / "reference/deps"
common = [pdn / "src/pdn", pdn / "src"]
common.extend(pdn / "lib" / lib / "include" for lib in ("native-drivers", "core", "alleycat-server"))
common.extend([deps / "ArduinoJson/src", deps / "nanopb"])
entries = []


def add(path, includes, *defines):
    args = ["g++", "-std=c++17", "-DNATIVE_BUILD", *defines]
    args.extend(f"-I{folder}" for folder in includes)
    entries.append(dict(directory=str(root), file=str(path), arguments=args + ["-c", str(path)]))


add(field / "power/power.cpp", [pdn, *common], "-DPERF_BUILD")
add(field / "server/server.cpp", [cli, pdn, *common], "-DPERF_BUILD")
add(cli / "test/game/native.cpp", [cli, pdn, *common], "-DPERF_BUILD")
add(field / "network/stress.cpp", [field / "network", field / "network/build/overlay",
    cli / "fuzz", cli / "side", *common], "-DFIELD4")
# run.sh removes the temporary IDF shims. Recreate its empty headers for clang-tidy.
shim = field / "ota/build"
shim.mkdir(exist_ok=True)
for header in "esp_app_format esp_image_format esp_ota_ops esp_partition esp_system esp_task_wdt spi_flash_mmap".split():
    (shim / (header + ".h")).touch()
add(field / "ota/cpp.cpp", [shim, pdn / "lib/core/include", pdn / "lib/esp32-drivers/include"])
Path("compile_commands.json").write_text(json.dumps(entries, indent=2))
