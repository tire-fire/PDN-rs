"""Build the original PDN display routines with a memory-backed U8g2 panel."""
import argparse
import re
import subprocess as sp
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PDN = HERE.parent / "cli-src/reference/pdn"
CORE = PDN / "lib/core/include"
GAME = PDN / "src/pdn/game"
DRIVER = PDN / "lib/esp32-drivers/include/device/drivers/esp32-s3/u8g2-display-driver.hpp"


def section(source, start, end):
    i = source.index(start)
    return source[i:source.index(end, i + len(start))]


def function(source, start):
    # The vendored definitions put their closing brace at the signature's indent.
    i = source.index(start)
    indent = source[source.rfind("\n", 0, i) + 1:i]
    return section(source, start, "\n" + indent + "}") + "\n" + indent + "}"


def adapter():
    def state(name):
        return (GAME / f"quickdraw-states/{name}-state.cpp").read_text()

    def commands(source):
        return re.findall(r"pdn->getDisplay\(\).*?render\(\);", source, re.S)

    resources = (GAME / "quickdraw-resources.hpp").read_text()
    driver = DRIVER.read_text()
    glyphs = re.findall(r'symbolGlyphMap\[.*?\] = (".*?");',
                        (PDN / "lib/core/src/game/symbol.cpp").read_text())
    assert len(glyphs) == 5
    glyph, dark, sent = commands(state("symbol").split("void SymbolState::advanceSymbolRender")[1])
    count = state("match-countdown")
    methods = [
        "Display* invalidateScreen(", "Display* drawText(const char* text,",
        "Display* drawImage(Image image,", "Display* drawImage(Image image)",
        "Display* drawButton(", "Display* renderGlyph(", "Display* setGlyphMode(", "Display* whiteScreen(",
    ]
    def shootout(name):
        return section(state("shootout-" + name), "d->invalidateScreen()", "d->render();")

    parts = dict(
        types="\n".join(section((CORE / path).read_text(), key, "};") + "};"
                         for path, key in [("game/player.hpp", "enum class Allegiance"),
                                           ("device/drivers/display.hpp", "enum class FontMode")]),
        resources=section(resources, "typedef std::map", "// Equivalent LEDColor") +
                  section(resources, "inline const ImageCollection*", "inline const char* digitGlyphs"),
        boost=section((GAME / "posse-manager.hpp").read_text(),
                      "static constexpr unsigned long BOOST_PER_SUPPORTER_MS", ";") + ";",
        driver="\n".join(function(driver, name).replace(" override", "") for name in methods),
        stats=section((GAME / "match-manager.hpp").read_text(), "struct LastMatchDisplay", "\n};")
              + "\n};\n" + function((GAME / "quickdraw-states.hpp").read_text(),
                                   "inline void renderLastMatchStats"),
        countdown=function(count, "ImageType MatchCountdown::getImageIdForStep").replace("MatchCountdown::", ""),
        symbols=", ".join(glyphs),
        boot=commands((PDN / "src/pdn/main.cpp").read_text())[-1],
        sleep=commands(state("sleep"))[0],
        wake=commands(state("awaken-sequence"))[0],
        idle=function(state("idle"), "void Idle::renderStats").split("{", 1)[1].rsplit("}", 1)[0],
        count=commands(count)[0],
        draw=commands(state("match"))[0],
        clear=commands(state("match-result"))[0],
        win=commands(state("win"))[0],
        lose=commands(state("lose"))[0],
        support=section(state("supporter-ready"), "if (lastResult != 0) {", "displayIsDirty = false;"),
        proposal=shootout("proposal"), bracket=shootout("bracket-reveal"),
        eliminated=shootout("eliminated"), aborted=shootout("aborted"),
        standings=shootout("final-standings"), watching=shootout("spectator"),
        glyph=glyph, dark=dark, sent=sent,
    )
    template = (HERE / "reference.cpp.in").read_text()
    return re.sub(r"@(\w+)@", lambda m: parts[m[1]], template)


def compile_reference(u8, work):
    csrc = u8 / "csrc"
    fonts = u8 / "tools/font/build/single_font_files"
    files = "u8g2_button u8g2_setup u8g2_buffer u8g2_hvline u8g2_ll_hvline u8g2_bitmap u8g2_font u8x8_8x8 u8g2_box u8g2_intersection"
    sources = [csrc / (f + ".c") for f in files.split()]
    sources += [fonts / f"u8g2_font_{f}.c" for f in
                ("twelvedings_t_all", "unifont_t_76", "tenfatguys_tr", "tenthinnerguys_t_all", "open_iconic_all_4x_t")]
    (work / "reference.cpp").write_text(adapter())
    sp.run(["gcc", "-O2", "-ffunction-sections", "-I", csrc, "-include", "u8g2.h",
            "-c", *sources], cwd=work, check=True)
    sp.run(["g++", "-std=c++17", "-O2", "-I", csrc, "-I", CORE, "reference.cpp",
            *work.glob("*.o"), "-Wl,--gc-sections", "-o", "reference"], cwd=work, check=True)
    return work / "reference"


def pack(exe):
    def frame(faction, state, page=0, symbol=0):
        data = sp.check_output([exe, str(faction), str(state), str(page), "0",
                                str(symbol), "0", "0", "0", "0"])
        assert len(data) == 1024 and any(data)
        return data

    # Page 8 suppresses the idle text; negative pages suppress the result card.
    frames = [(6, 0), (7, 0), (8, 8), (13, 1), (13, 2), (13, 3),
              (14, 0), (18, -1), (19, -1)]
    backgrounds = b"".join(frame(f, s, p) for f in range(4) for s, p in frames)
    icons = bytearray()
    for i in range(5):
        screen = frame(0, 28, symbol=i)
        for y in range(2, 6):
            icons += screen[128*y+48:128*y+80]
    glyphs = sp.check_output([exe, "glyphs"])
    assert len(glyphs) == 2 * 95 * 61
    extra = b"".join(frame(0, s, p) for s, p in
                     [(1, -1), (22, 0), (23, 0), (24, 0), (25, 0), (26, 0),
                      (26, 1), (27, 0), (31, 0), (32, 0), (33, 0), (33, 1), (34, 0)])
    for state, count in [(97, 10), (98, 8)]:
        for i in range(count):
            screen = frame(0, state, i)
            assert not any(screen[256:])
            for y in range(2):
                assert not any(screen[y*128+24:(y+1)*128])
                extra += screen[128*y:128*y+24]
    metrics = sp.check_output([exe, "metrics"])
    curve = (CORE / "utils/easing-curves.hpp").read_text()
    levels = bytes(map(int, re.findall(r"\d+", section(curve, "EASE_IN_OUT_CURVE[256]", "};").split("{")[1])))
    assert len(metrics) == 190 and len(levels) == 256
    return backgrounds + frame(0, 99) + icons + glyphs + extra + metrics + levels


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("u8g2", type=Path)
    parser.add_argument("--update", action="store_true", help="replace the Rust artwork pack")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        oracle = compile_reference(args.u8g2.resolve(), Path(tmp))
        asset = HERE.parents[1] / "src/app/ui/art.bin"
        data = pack(oracle)
        if args.update:
            asset.write_bytes(data)
        elif data != asset.read_bytes():
            raise SystemExit("art.bin differs from the C++ display assets")
        else:
            import os
            sp.run(["cargo", "test", "--locked", "--release", "--test", "artwork",
                    "--", "--ignored", "--nocapture"], cwd=HERE.parents[1],
                   env=dict(os.environ, PDN_DISPLAY_REFERENCE=str(oracle)), check=True)
