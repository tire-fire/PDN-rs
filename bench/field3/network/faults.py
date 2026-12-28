"""Directed radio, serial and simultaneous faults. Scripts use simulated ms.

rf seed loss% delay jitter queue_capacity duplication% send_refusal%
Queue capacity zero means unlimited; positive capacity limits pending
receiver copies (including fan-out). Jitter is uniform from zero to the
configured maximum, delivered at the next 5 ms tick. An edge override
changes post-send loss for that direction even on a broadcast. Every
script starts a fresh process and uses the same seeds for all masks.
"""
DUEL = """advance-to 0 14 15000
wait 230
b 0
wait 180
b 1
wait 4500
assert duel 0 1
"""
CHAIN = """add hunter
add hunter
add hunter
cable 0 1
cable 1 2
cable 2 3
wait 2100
"""
READY = """wait 7000
expect 0 state 22
expect 1 state 22
expect 2 state 22
expect 3 state 22
b 1
b 3
b 0
b 2
"""
END = """play 65000
assert ring 0,1,2,3
"""


def cases():
    for seed in (7001, 7127, 7331):
        for name, config in (
            ("loss", "25 0 0 0 0 0"),
            ("latency", "0 100 0 0 0 0"),
            ("jitter", "0 20 240 0 0 0"),
            ("duplicate", "0 0 30 0 70 0"),
            ("refusal", "0 0 0 0 0 35"),
            ("asymmetric", "0 0 0 0 0 0\nedge 0 1 60"),
            ("combined", "12 15 140 0 25 10"),
        ):
            yield f"rf-{name}-{seed}", f"add bounty\nrf {seed} {config}\ncable 0 1\n" + DUEL

    # The receiver never sees these accepted transmissions. Restore the
    # impaired direction only after firing, still within result recovery.
    for a,b in ((0,1),(1,0)):
        yield f"radio-silent-draw-{a}", f"""add bounty
cable 0 1
advance-to 0 14 12000
wait 230
edge {a} {b} 100
b 0
wait 180
b 1
wait 320
edge {a} {b} 0
wait 4500
assert duel 0 1
"""
    for seed in (7401, 7509):
        for name, cfg in (
            ("congestion", "0 90 80 4 0 0"),
            ("loss", "12 5 15 0 0 0"),
            ("oneplayer", "0 0 0 0 0 0\nedge 0 2 60\nedge 1 2 60\nedge 3 2 60"),
        ):
            yield f"ringrf-{name}-{seed}", CHAIN+f"rf {seed} {cfg}\ncable 3 0\n"+READY+END

    for ms in (60, 430, 3000):
        for kind in ("cut", "mute"):
            start, stop = ("cut 1", "cable 1 2") if kind=="cut" else ("mute 1 on","mute 1 off")
            # Ring remains partially wired. Both outer links must survive.
            hold = f"{start}\nwait {ms}\nexpect 0 links 2\nexpect 3 links 2\n"
            yield f"jack-{kind}-{ms}", CHAIN+"cable 3 0\nwait 4500\n"+hold+stop+"\n"+READY+END
        yield f"jack-bounce-{ms}", "add bounty\n"+(
            f"cable 0 1\nwait 65\ncut 0\nwait {ms}\n"*6
        )+"assert clean 0,1\ncable 0 1\n"+DUEL

    # Repeated contact chatter, asymmetric serial loss and an impaired
    # wireless medium during one session, followed by normal conditions.
    for seed in (8100, 8150):
        yield f"combined-jack-radio-{seed}", (
            CHAIN+f"rf {seed} 8 10 40 16 20 5\ncable 3 0\nwait 3500\nmute 2 on\n"+
            ("cut 1\nwait 150\ncable 1 2\nwait 80\n"*5)+
            "mute 2 off\nwait 2200\nrf 1 0 0 0 0 0 0\n"+READY+END
        )
