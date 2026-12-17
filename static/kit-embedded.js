// Kit JEV 100 embedded directly in the Playground workspace.
// Every app opens in a full-viewport modal through the same-origin proxy.
(() => {
  const state = {
    apps: [],
    loaded: false,
    loading: false,
    filter: "all",
    query: "",
    activeId: null,
    listenersBound: false,
  };

  const CATEGORY_LABELS = {
    "ao-vivo": "Live",
    imediata: "Instant",
    atendimento: "Support",
    confianca: "Trust",
    vendas: "Sales",
    dados: "Data",
    construtores: "Builders",
    voz: "Voice",
    educacao: "Education",
    radares: "Radar",
    juridico: "Legal",
    "casa-jogos": "Home & Games",
    modelos: "Decision models",
  };
  const CATEGORY_ORDER = Object.keys(CATEGORY_LABELS);

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function categoryLabel(slug) {
    if (CATEGORY_LABELS[slug]) return CATEGORY_LABELS[slug];
    if (!slug) return "Other";
    return String(slug)
      .replace(/[-_]+/g, " ")
      .replace(/\b\w/g, (letter) => letter.toUpperCase());
  }

  function bindControls() {
    if (state.listenersBound) return;
    state.listenersBound = true;

    const search = document.getElementById("kjev-search");
    if (search) {
      search.addEventListener("input", () => {
        state.query = search.value.trim().toLowerCase();
        render();
      });
    }

    document.querySelectorAll("#kit_jev_filters .kjev-chip").forEach((button) => {
      button.addEventListener("click", () => {
        state.filter = button.dataset.filter || "all";
        document
          .querySelectorAll("#kit_jev_filters .kjev-chip")
          .forEach((chip) => chip.classList.toggle("active", chip === button));
        render();
      });
    });

    const modal = document.getElementById("kjev-work-modal");
    const closeBtn = document.getElementById("kjev-work-close");
    const stopBtn = document.getElementById("kjev-work-stop");
    if (closeBtn) closeBtn.addEventListener("click", closeKjevWork);
    if (stopBtn) {
      stopBtn.addEventListener("click", async () => {
        await stopKjevWork();
        const status = document.getElementById("kjev-work-status");
        if (status) {
          status.className = "kjev-work-status";
          status.textContent = "Stopped. Close this window or choose another app.";
        }
      });
    }
    if (modal) {
      modal.addEventListener("click", (event) => {
        if (event.target === modal) closeKjevWork();
      });
    }
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" && event.key !== "Esc") return;
      const workModal = document.getElementById("kjev-work-modal");
      if (workModal && !workModal.hidden) closeKjevWork();
    });
  }

  function filteredApps() {
    return state.apps.filter((app) => {
      if (state.filter === "works" && app.modelo) return false;
      if (state.filter === "models" && !app.modelo) return false;
      if (!state.query) return true;
      const haystack = [
        app.id,
        app.titulo,
        app.resumo,
        app.categoria,
        app.tipo,
        app.motor,
      ]
        .filter(Boolean)
        .join(" ")
        .toLowerCase();
      return haystack.includes(state.query);
    });
  }

  function renderKpis() {
    const host = document.getElementById("kjev-kpis");
    if (!host) return;
    host.innerHTML = "";
    const works = state.apps.filter((app) => !app.modelo).length;
    const models = state.apps.filter((app) => app.modelo).length;
    const withKey = state.apps.filter((app) => app.com_gabarito).length;
    const items = [
      ["Total apps", `${state.apps.length}`, "inside Playground"],
      ["Interactive works", `${works}`, "Node apps"],
      ["Decision models", `${models}`, "choice · noul · score"],
      ["With answer key", `${withKey}`, "local evaluation"],
    ];
    for (const [label, value, hint] of items) {
      const card = el("div", "kjev-kpi");
      card.appendChild(el("span", "kjev-kpi-label", label));
      const strong = el("strong", "kjev-kpi-value", value);
      strong.appendChild(el("small", null, hint));
      card.appendChild(strong);
      host.appendChild(card);
    }
  }

  function appCard(app) {
    const card = el("button", "kjev-card");
    card.type = "button";
    card.title = `Open ${app.titulo} full screen`;
    const top = el("div", "kjev-card-top");
    top.appendChild(el("span", "kjev-card-emoji", app.emoji || "🧩"));
    const title = el("div", "kjev-card-titles");
    title.appendChild(el("strong", "kjev-card-title", app.titulo || app.id));
    const meta = app.modelo
      ? `Decision model${app.motor ? ` · ${app.motor}` : ""}`
      : "Interactive work";
    title.appendChild(el("span", "kjev-card-meta", meta));
    top.appendChild(title);
    card.appendChild(top);
    card.appendChild(el("p", "kjev-card-summary", app.resumo || ""));
    const tags = el("div", "kjev-card-tags");
    tags.appendChild(el("span", "kjev-tag", app.modelo ? "model" : "interactive"));
    if (app.categoria) tags.appendChild(el("span", "kjev-tag", categoryLabel(app.categoria)));
    if (app.com_gabarito) tags.appendChild(el("span", "kjev-tag key", "answer key"));
    card.appendChild(tags);
    card.addEventListener("click", () => openKjevWork(app));
    return card;
  }

  function render() {
    const host = document.getElementById("kjev-sections");
    const status = document.getElementById("kjev-status");
    if (!host) return;
    host.innerHTML = "";
    const apps = filteredApps();
    if (status) {
      status.className = "kjev-status";
      status.textContent = `${apps.length} of ${state.apps.length} Kit JEV apps shown · click any card to open it full screen`;
    }
    if (apps.length === 0) {
      host.appendChild(el("p", "kjev-empty", "No Kit JEV app matches this search."));
      return;
    }

    const groups = new Map();
    for (const app of apps) {
      const key = app.categoria || "other";
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(app);
    }
    const keys = [...groups.keys()].sort((a, b) => {
      const ai = CATEGORY_ORDER.indexOf(a);
      const bi = CATEGORY_ORDER.indexOf(b);
      if (ai === -1 && bi === -1) return a.localeCompare(b);
      if (ai === -1) return 1;
      if (bi === -1) return -1;
      return ai - bi;
    });

    for (const key of keys) {
      const group = groups.get(key);
      const section = el("section", "kjev-section");
      const head = el("div", "kjev-section-head");
      head.appendChild(el("h3", null, categoryLabel(key)));
      head.appendChild(el("span", null, `${group.length} app${group.length === 1 ? "" : "s"}`));
      section.appendChild(head);
      const grid = el("div", "kjev-grid");
      for (const app of group) grid.appendChild(appCard(app));
      section.appendChild(grid);
      host.appendChild(section);
    }
  }

  async function stopKjevWork() {
    const id = state.activeId;
    state.activeId = null;
    const frame = document.getElementById("kjev-work-frame");
    if (frame) frame.src = "about:blank";
    if (!id) return;
    try {
      await fetch(`/api/v1/kit/work/${encodeURIComponent(id)}/stop`, {
        method: "POST",
      });
    } catch (_) {}
  }

  async function closeKjevWork() {
    await stopKjevWork();
    const modal = document.getElementById("kjev-work-modal");
    if (modal) modal.hidden = true;
    document.body.style.overflow = "";
  }

  async function openKjevWork(app) {
    const modal = document.getElementById("kjev-work-modal");
    const title = document.getElementById("kjev-work-title");
    const meta = document.getElementById("kjev-work-meta");
    const status = document.getElementById("kjev-work-status");
    const frame = document.getElementById("kjev-work-frame");
    if (!modal || !frame) return;
    await stopKjevWork();
    state.activeId = app.id;
    modal.hidden = false;
    document.body.style.overflow = "hidden";
    if (title) title.textContent = `${app.emoji || "🧩"} ${app.titulo || app.id}`;
    if (meta) {
      meta.textContent = app.modelo
        ? `Decision model${app.motor ? ` · ${app.motor}` : ""}`
        : "Interactive work";
    }
    if (status) {
      status.className = "kjev-work-status";
      status.textContent = "Starting the Node app inside the Playground…";
    }
    frame.src = "about:blank";
    try {
      const response = await fetch(
        `/api/v1/kit/work/${encodeURIComponent(app.id)}/start`,
        { method: "POST" },
      );
      const data = await response.json();
      if (!response.ok || !data.ok) {
        throw new Error(data.error || `HTTP ${response.status}`);
      }
      if (state.activeId !== app.id) {
        await fetch(`/api/v1/kit/work/${encodeURIComponent(app.id)}/stop`, {
          method: "POST",
        }).catch(() => {});
        return;
      }
      frame.src = data.proxy_url || data.url;
      if (status) {
        status.textContent = `Running inside the Playground · ${data.provider || "ALR local"} · $0.00`;
      }
    } catch (err) {
      if (state.activeId !== app.id) return;
      state.activeId = null;
      if (status) {
        status.className = "kjev-work-status erro";
        status.textContent =
          "Could not start this app: " +
          (err && err.message ? err.message : String(err));
      }
    }
  }

  async function initKitEmbedded() {
    bindControls();
    if (state.loading || state.loaded) return;
    state.loading = true;
    const status = document.getElementById("kjev-status");
    if (status) {
      status.className = "kjev-status";
      status.textContent = "Loading the Kit JEV catalog…";
    }
    try {
      const response = await fetch("/api/v1/kit/catalog", {
        cache: "no-store",
      });
      const catalog = await response.json();
      if (!response.ok) throw new Error(catalog.error || `HTTP ${response.status}`);
      state.apps = Array.isArray(catalog.apps) ? catalog.apps : [];
      state.loaded = true;
      renderKpis();
      render();
    } catch (err) {
      if (status) {
        status.className = "kjev-status erro";
        status.textContent =
          "Could not load the Kit JEV catalog: " +
          (err && err.message ? err.message : String(err));
      }
    } finally {
      state.loading = false;
    }
  }

  window.initKitEmbedded = initKitEmbedded;

  const params = new URLSearchParams(window.location.search);
  const requestedView = params.get("view") || params.get("category");
  if (requestedView === "kit_jev" || requestedView === "kit-jev") {
    if (typeof window.selectCategory === "function") {
      window.selectCategory("kit_jev");
    }
  }
})();
