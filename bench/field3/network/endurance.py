"""Paired scripted play sessions and volatile-state loss.

All match actions run at the native 5 ms step. A jump advances idle time,
never a live duel or pending upload. Check both roles after every game.
"""
from random import Random


def totals(won, lost, pending):
    return (f"expect 0 wins {won}\nexpect 1 losses {won}\n"
            f"expect 1 wins {lost}\nexpect 0 losses {lost}\n"
            f"expect 0 queued {pending}\nexpect 1 queued {pending}\n")


def play(first, reaction=180, gap=180):
    return (f"cable 0 1\nadvance-to 0 14 12000\nwait {reaction}\n"
            f"b {first}\nwait {gap}\nb {1-first}\nwait 600\n")


def finish():
    # Wait for the upload, sleep through the 60 s cooldown, then wake.
    return ("disconnect 0\nwait 15000\nexpect 0 state 6\nexpect 1 state 6\n"
            "jump 61000\nwait 2600\nassert idle 0,1\n")


def drain(n):
    # Repeat explicit uploads for adapters that drain a single batch at a time.
    return ("checkpair 0 1\nhttp online\n" + "upload 0\nupload 1\n" * ((n + 15) // 16)
            + "wait 2000\nexpect 0 queued 0\nexpect 1 queued 0\nsynced 0\nsynced 1\n")


def reboot(*ids):
    return "".join(f"snapshot {i}\npower {i}\npersist {i}\n" for i in ids)


def soak(seed, games):
    r = Random(seed)
    lines = ["add bounty\nhttp online\n"]
    wins = 0
    for game in range(1, games + 1):
        if game > 1 and (game - 1) % 50 == 0:
            # Fast forward across long breaks between sessions.
            lines.append("jump 86400000\nassert idle 0,1\n")
        first = r.randrange(2)
        wins += first == 0
        lines += [play(first, r.randrange(110, 320, 5), r.randrange(95, 360, 5)),
                  totals(wins, game - wins, 1), "checkpair 0 1\nsnapshot 0\nsnapshot 1\n",
                  finish(), totals(wins, game - wins, 0), "synced 0\nsynced 1\n"]
    return "".join(lines)


def capacity():
    lines = ["add bounty\nhttp offline\n"]
    for game in range(1, 256):
        scores = totals((game + 1)//2, game//2, game)
        lines += [play((game-1) % 2), scores, finish(), scores]
    # A full queue must not silently score an unstorable result.
    lines += ["checkpair 0 1\nsnapshot 0\nsnapshot 1\ncable 0 1\nwait 6500\nb 0\nwait 200\nb 1\n"
              "wait 2000\ndisconnect 0\nwait 2000\n", totals(128, 127, 255),
              "persist 0\npersist 1\n", reboot(0, 1), "wait 3000\n", drain(255)]
    return "".join(lines)


def cases():
    for phase, setup in [
            ("countdown", "advance-to 0 13 5000\nwait 950\n"),
            ("draw", "advance-to 0 14 12000\nwait 150\n"),
            ("one-press", "advance-to 0 14 12000\nwait 150\nb 0\nwait 25\n")]:
        for target in [0, 1]:
            # Remove the cable and cut power before the next tick.
            yield f"power-{phase}-{target}", (
                "add bounty\ncable 0 1\n" + setup + f"disconnect 0\npower {target}\n"
                + "wait 7000\nassert idle 0,1\nassert clean 0,1\n" + play(1)
                + totals(0, 1, 1))
    for phase, delay in [("result", 0), ("upload", 7600)]:
        yield f"power-{phase}-both", (
            "add bounty\nhttp offline\n" + play(0) + totals(1, 0, 1)
            + f"disconnect 0\nwait {delay}\n" + reboot(0, 1)
            + "wait 3000\nexpect 0 queued 1\nexpect 1 queued 1\n" + drain(1))
    yield "power-multiple-faults", (
        "add bounty\nhttp offline\nduplicate on\ndrop 3\n" + play(1)
        + totals(0, 1, 1) + finish()
        + "cable 0 1\nadvance-to 0 13 5000\nradio offline\nwait 200\ndisconnect 0\n"
        + reboot(0, 1) + "wait 3000\nradio online\nexpect 0 queued 1\nexpect 1 queued 1\n"
        + drain(1))
    yield "capacity-255-plus-one", capacity()
    yield "soak-1000", soak(5300, 1000)
    for seed in range(4):
        yield f"soak-{seed}", soak(4450+seed, 250)
