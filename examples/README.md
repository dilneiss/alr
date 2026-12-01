# Kit JEV 100 Apps — examples inside ALR

A copy of `D:/herd/maestros/anexos/kit-jev/kit-jev-100-apps` (the Maestros da IA library),
brought here to serve as:

1. **Example corpus** for the 16 motion/HTML/Canvas libraries, the 16 movement libraries
   and the ~100 screens (apps) that call typed decisions.
2. **Test bench** for the ALR engine: every app sends `state` + `questions` on the same
   contract as JEV (`{model, state, questions}` → `{answers}`), so the same app can run
   against local ALR and be compared with the real JEV.

## How ALR reaches the same answer level as JEV

ALR has two layers:

| layer | when | how |
|---|---|---|
| local heuristic (System 1) | default, zero tokens | lexical, offline, ~1 ms |
| teacher (JEV parity) | `ALR_TEACHER_URL` + `ALR_TEACHER_KEY` set | forwards the decision and returns the JEV answer |

The library's `scripts/serve.mjs` starts ALR with the teacher already pointed at
`http://127.0.0.1:5273/api/decide-jev` (a route that always uses JEV), so both
engines answer the same — measured: `noul 0.64` on ALR and `noul 0.64` on JEV for the
same state.

Teacher diagnostics: `ALR_TEACHER_LOG` (`serve.mjs` points it at `data-alr-teacher.log`;
when run by hand, the default is `<tmp>/alr-teacher.log`). It only writes when something fails.

`state` accepts **a string or an object** (`{"contexto": …, "tarefa": …}`) — that is what the apps send.

## Running

```bash
# without the teacher (local heuristic)
D:/herd/alr-target/release/alr.exe playground --port 3000

# with the teacher (parity with JEV)
ALR_TEACHER_URL=http://127.0.0.1:5273/api/decide-jev \
ALR_TEACHER_KEY=local \
D:/herd/alr-target/release/alr.exe playground --port 3000
```

```bash
curl -X POST http://127.0.0.1:3000/api/v1/decisions \
  -H 'Content-Type: application/json' \
  -d '{"state":{"tarefa":"Cliente: integra com Clinicorp? uso em 3 unidades"},
       "questions":{"quer_comprar":{"type":"noul","instructions":"Intencao real de compra?"}}}'
```

## Careful

- The kit's `.gitignore` still applies (do not version generated media).
- The mirror is byte-for-byte identical to the original; check with `node scripts/check-sync.mjs`
  in the maestros repository (it compares this directory with `anexos/kit-jev/kit-jev-100-apps`).
- This directory is a read-only copy: edit the version in `maestros/anexos/kit-jev/`.
