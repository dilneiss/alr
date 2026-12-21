# Hostinger: how the kit handles your account and your VPS

This is the protocol the kit (and your agent) follow. It comes from real operation of several Hostinger VPS instances: what
works, what is dangerous, and the pitfalls that already cost time.

## The API token
- Where to create it: hPanel → **https://hpanel.hostinger.com/api** → **Generate token** → give it a name ("jev-kit") and a short
  expiry (1 month) → **Generate**.
- **Copy it right away:** the value appears only once. If you lose it, generate another.
- The token is valid for the **whole account**: there is no read-only token. With it one can reinstall a VPS, delete
  firewall rules, rewrite DNS, and even buy with the registered card. Therefore:
  - keep it in `segredos/hostinger-token.txt` (the kit creates the file readable only by you);
  - delete the token in hPanel when you no longer need it (the kit only needs it during setup and when publishing again).
- The API: `https://developers.hostinger.com/api/...`, header `Authorization: Bearer <token>`.

## What the kit does on your account
**It only reads**, except for these writes, each one requiring your "yes" first:

| Write | Purpose | How to undo |
|---|---|---|
| `POST /api/vps/v1/virtual-machines/{id}/ssh-keys` | enter the VPS without a root password (the key goes to root's `authorized_keys` within 1 minute) | `node kit/jev-kit.mjs ssh remove --confirm` |
| `POST /api/vps/v1/virtual-machines/{id}/snapshot` | a picture of the VPS before changes | Hostinger keeps **one** snapshot per VPS: creating another **replaces** the previous one |
| `POST /api/vps/v1/firewall/{id}/rules` and `.../sync/{vm}` | open ports 80 and 443, if the VPS has an active Hostinger firewall | delete the rule in hPanel (VPS → Firewall) |
| `PUT /api/dns/v1/zones/{domain}` | A records `jev` and `jev-<app>` for your domain, if its DNS is on this account | delete the records in hPanel (Domains → DNS) |

**Locked in the kit code**: buying, reinstalling (`recreate`), deleting, powering on, powering off, or rebooting a VPS, changing the
root password, restoring backups, and any billing route.

Reads used: `GET /api/vps/v1/virtual-machines` (the gate and VPS choice), `.../{id}`, `.../{id}/snapshot`,
`.../{id}/actions`, `GET /api/vps/v1/firewall/{id}`, and `GET /api/dns/v1/zones/{domain}`.

## The gate
- The gate calls `GET /api/vps/v1/virtual-machines` with your token. It passes if the account has at least one VPS that is not
  deleted, suspended, or in error. The result, without the token, is kept in `.kit/gate.json` and is valid for 7 days.
- During `publish`, the kit checks again, at that moment, that the destination IP belongs to an active VPS in your account. Only then does it write the
  stamp `/etc/jev-kit/gate.json` on the VPS. Without that stamp, the gateway answers no decision.
- **A VPS shared with you by another account** ("Shared with me" in hPanel) **does not appear** in the API with your
  token: use a token from the account that owns the VPS.

## On the VPS
- **System:** Ubuntu 24.04 (or 22.04, or Debian). If the VPS came with another system or a panel, the kit warns. Changing the
  system is done through hPanel (VPS → Operating system) and **erases everything**: only the person decides.
- **What `prepare` does** (safe to run several times):
  - installs Docker through the official script;
  - limits Docker log size;
  - creates 2 GB of swap on VPS instances with less than 6 GB of RAM and no swap;
  - if ufw is **on**, allows ports 80 and 443;
  - creates `/etc/jev-kit` (root-only) and `/opt/jev-kit`.

  It deletes nothing, does not reset the firewall, does not turn on a firewall that was off, and does not stop other programs' services.
- **Ports 80 and 443:** HTTPS needs them. If another program uses them (another site, Traefik from "Docker + Traefik" templates,
  nginx), the kit shows who it is and waits for your "yes" to stop it (`vps open-ports --confirm`). It records what it stopped, and
  `vps restore-ports --confirm` turns it back on.
- **Where things live:**
  - code: `/opt/jev-kit/app` (Docker Compose project `jevkit`, shown in hPanel's Docker Manager);
  - configuration and keys: `/etc/jev-kit/*.env` (600);
  - app data: Docker volumes `jevkit_*`.
- **Free address:** every VPS has the name `srvNNNNNNN.hstgr.cloud`, and any subdomain of it points to the VPS (for
  example, `jev.srvNNNNNNN.hstgr.cloud`). The HTTPS certificate is issued automatically by Let's Encrypt.

## Known pitfalls
- **Busy VPS:** while Hostinger runs a backup or snapshot, the VPS has `actions_lock: locked` and other API actions
  fail. The first weekly backup of a full VPS can take more than 1 hour. Wait for `unlocked`.
- **Hostinger Cloudflare:** some HTTP clients get `403 error code: 1010`. The kit uses Node's `fetch` and, if
  blocked, retries through `curl`.
- **New SSH key:** valid within ~1 minute after registration; the kit tests again on its own.
- **Reinstalled VPS:** the SSH fingerprint changes and `ssh test` warns. The kit forgets the old one and you test again.
- **New DNS:** takes 1 to 30 minutes. The kit queries public resolvers (Google and Cloudflare), because your computer's cache
  may keep "does not exist" for up to 1 hour.
- **Cloudflare on your domain:** keep the `jev` and `jev-*` records on the **grey** cloud (DNS only), or the certificate will not
  be issued.
