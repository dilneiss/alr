#!/usr/bin/env python3
"""R81 changes only typed grammar constraints; reuse frozen R76/R78 weights."""
import shutil
import v9_9_3_eval_native_round77_78 as ev
old=ev.R78
ev.R78=ev.ROOT/"target/round81"
for name in ("freeze.json","linker.json"):
    dest=ev.R78/name
    if dest.exists():assert dest.read_bytes()==(old/name).read_bytes()
    else:shutil.copyfile(old/name,dest)
if __name__=="__main__":ev.main()
