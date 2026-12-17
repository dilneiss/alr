// Registers the 100 Kit JEV apps as regular Playground items in existing
// sections. Clicking any item opens the app in a full-viewport modal through
// the same-origin proxy.
(() => {
  const state = {
    apps: [],
    loaded: false,
    loading: false,
    activeId: null,
    listenersBound: false,
    registered: false,
    itemsById: new Map(),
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
  };

  // Existing Playground sections that host each Kit JEV category.
  const SECTION_BY_CATEGORY = {
    construtores: "decisions",
    "casa-jogos": "games",
    dados: "database",
    voz: "automation",
    atendimento: "automation",
    imediata: "automation",
    juridico: "automation",
    confianca: "qa",
    vendas: "agent_ops",
    radares: "agent_ops",
    "ao-vivo": "agent_ops",
    educacao: "tutorials",
  };

  function categoryLabel(slug) {
    if (CATEGORY_LABELS[slug]) return CATEGORY_LABELS[slug];
    if (!slug) return "Kit JEV";
    return String(slug)
      .replace(/[-_]+/g, " ")
      .replace(/\b\w/g, (letter) => letter.toUpperCase());
  }

  function sectionFor(app) {
    return (
      SECTION_BY_CATEGORY[app.categoria] ||
      (app.modelo ? "decisions" : "automation")
    );
  }

  function bindControls() {
    if (state.listenersBound) return;
    state.listenersBound = true;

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
          status.textContent =
            "Stopped. Close this window or choose another Playground item.";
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

  function registerCatalog(apps) {
    const menu = window.ALR_MENU_CATEGORIES;
    if (!menu || state.registered) return;
    state.registered = true;

    for (const app of apps) {
      const sectionKey = sectionFor(app);
      const section = menu[sectionKey];
      if (!section || !Array.isArray(section.items)) continue;
      const label = categoryLabel(app.categoria);
      const sub = app.resumo ? `${label} — ${app.resumo}` : label;
      const item = {
        id: `kit_${app.id}`,
        view: `kit_${app.id}`,
        title: app.titulo || app.id,
        sub,
        icon: app.emoji || "🧩",
        badge: app.modelo ? "Model" : "App",
        kitApp: app,
      };
      section.items.push(item);
      state.itemsById.set(app.id, { item, sectionKey });
    }
    if (typeof window.refreshPlaygroundSubmenu === "function") {
      window.refreshPlaygroundSubmenu();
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
    if (!app) return;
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
    try {
      const response = await fetch("/api/v1/kit/catalog", {
        cache: "no-store",
      });
      const catalog = await response.json();
      if (!response.ok) throw new Error(catalog.error || `HTTP ${response.status}`);
      state.apps = Array.isArray(catalog.apps) ? catalog.apps : [];
      registerCatalog(state.apps);
      state.loaded = true;

      const params = new URLSearchParams(window.location.search);
      const requestedApp = params.get("kit") || params.get("app");
      if (requestedApp) {
        const entry = state.itemsById.get(requestedApp);
        if (entry) {
          if (typeof window.selectCategory === "function") {
            window.selectCategory(entry.sectionKey, false);
          }
          window.__activeKitItemId = entry.item.id;
          if (typeof window.activateSubmenuItem === "function") {
            window.activateSubmenuItem(entry.item);
          }
        }
      }
    } catch (err) {
      console.error("Could not load the Kit JEV catalog:", err);
    } finally {
      state.loading = false;
    }
  }

  window.openKitJevWork = openKjevWork;
  window.initKitEmbedded = initKitEmbedded;

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initKitEmbedded);
  } else {
    initKitEmbedded();
  }
})();
