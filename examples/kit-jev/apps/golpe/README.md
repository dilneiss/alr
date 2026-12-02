# Scam Detector

> **In Kit Jev:** this app runs on your Hostinger VPS, at `https://jev-golpe.<your domain>`, behind the kit login. To change anything, edit the files in this folder and run `node kit/jev-kit.mjs publicar`. To take the app to another project: `node kit/jev-kit.mjs exportar golpe`.


Paste any suspicious message (WhatsApp, SMS, email) and Jev answers, in ~350 ms, whether it is a scam, which type, which
warning signs appear and what to do — even while you type.

## Why this is a smart use of Jev
- **One call, 12 questions**: verdict (`noul`), scam type (`choice` with 12 Brazilian types), severity (`score`
  0–4), guidance (`choice` among 7 actions) and 8 warning signs (`noul`). An LLM would take seconds and could invent
  categories; Jev always returns one of the valid options, with a calibrated probability.
- **Real time**: the analysis re-runs at every typing pause — you can watch the verdict change when "faz um pix" arrives.
- **Cost**: ~US$ 0.00006 per analysis → 1 million messages ≈ US$ 60. Viable to run on every SMS of a bank.
- All the displayed text (guidance, labels) is written by us; Jev only decides. Zero hallucination.

## Questions sent (see `server.mjs`)
| id | type | what it decides |
|---|---|---|
| `e_golpe` | noul | probability of being a scam |
| `tipo` | choice | falso_parente, falso_banco, taxa_entrega, emprego_falso, investimento_milagroso, roubo_de_conta, premio_falso, boleto_falso, romance, sequestro_falso, outro_golpe, nao_e_golpe |
| `gravidade` | score | none → critical (5 levels) |
| `acao` | choice | 7 actions (block, confirm through another channel, talk to the bank in the app, do not click, never share a code, be suspicious, you may reply) |
| `sinal_*` (8) | noul | urgency, asks for money, asks for code/data, suspicious link, uses a known identity, too good to be true, number change, threat |

Verdict: `e_golpe` ≥ 0.70 → SCAM; ≥ 0.35 → SUSPICIOUS; otherwise LOOKS SAFE.

## Measured (2026-09-23, from Brazil)
Latency 340–490 ms per analysis; cost US$ 0.000062 (≈1,480 input tokens). Hit rate on the examples: fake relative 96%,
postal fee 95%, Saturday lunch 2%, real purchase notification 32% (safe).

## 60 s video script
1. Open the page: the open manila folder, with the evidence bag on the left and the blank report ("Awaiting evidence") on
   the right. The top bar shows live latency and cost.
2. Click the card **Case 01 · "Mom, I changed my number"** → the red SCAM stamp hits the report: "IT IS A SCAM", ~97% on
   the gauge, fake-relative type, confirmed findings highlighted and the action "Confirm through another channel before paying."
3. Click the card **Case 09 · Saturday lunch** → blue LEGITIMATE stamp, "LOOKS SAFE", ~2% (showing it does not flag
   everything as a scam). Every analyzed card gets the verdict seal.
4. Click **Clear** and type slowly: "hi, it's me, I changed my number" (report in draft, SUSPICIOUS stamp, ~40%)
   … "can you pix me 800?" — the gauge rises and the stamp hits again, now SCAM (~93%), while you type.
5. Open **"See what Jev sees"** (the magnifier button in the top bar) to show the 12 questions and the raw
   probabilities.

## Limitations
Messages from 8 to 4,000 characters. It does not open links or check phone numbers; it judges the text only. Limit of 50 analyses/min per IP.
