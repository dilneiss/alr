# Common problems

| Symptom | Likely cause | What to do |
|---|---|---|
| "Gate closed: missing the Hostinger API token" | `segredos/hostinger-token.txt` is empty | `node kit/jev-kit.mjs token hostinger --open`, paste, save |
| "Hostinger rejected the token (401)" | token expired, deleted, or copied partially | generate another in hPanel (https://hpanel.hostinger.com/api) |
| "your account has no active VPS" | account without a VPS, or the VPS belongs to another account | get one at https://www.hostinger.com/vps-hosting, or use the token of the account that owns it |
| `ssh test`: "the VPS rejected the key" | the kit's key is not on the VPS | `ssh register --confirm`, or register manually in hPanel |
| `ssh test`: "no connection" | VPS off, wrong IP, or firewall blocking port 22 | power on the VPS in hPanel; check the Hostinger firewall |
| `prepare`: "ports 80/443 occupied" | another site or proxy on the VPS | `vps diagnose` shows who it is; decide with the person |
| `publish` stops during the build | low memory (4 GB VPS with many apps) | remove heavy apps (`apps remove qa`) or use a larger VPS; `prepare` creates swap |
| `verify`: "no HTTPS yet" | the certificate is still being issued | wait 2 minutes and run it again; wrong DNS also causes this |
| `verify`: domain "points somewhere else" | wrong A record or orange Cloudflare cloud | fix the record; grey cloud |
| App shows "budget exhausted" | daily cap reached | `budget --day 5`, then `publish` |
| App shows "no credit" (402) | OpenRouter account empty | top up at https://openrouter.ai/credits |
| App shows "rejected this text at the edge" | Jev's provider blocked text that looked like an attack (SQL, `../`) | reword the text; it is a provider protection |
| App shows "gate" / "verified Hostinger VPS" | the gate stamp disappeared from the VPS | run `node kit/jev-kit.mjs publish` again |
| Estúdio or Mini Cluely without written text | text model off or out of credit | `llm cloud`, then `publish`; check the credit |
| Microphone or camera does not open | the browser only allows them over HTTPS and asks for permission | open through the `https://` address, accept the permission; use Chrome or Edge |

To see an app's logs: `node kit/jev-kit.mjs logs <id>`. To see everything at once:
`node kit/jev-kit.mjs status` and `node kit/jev-kit.mjs verify`.
