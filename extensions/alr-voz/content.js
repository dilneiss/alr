// ALR Voice content script: page automation, semantic clicks, and ordinal selection

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (message.type === "CLICK_ORDINAL") {
    const result = performOrdinalClick(message.targetType || "link", message.index || 0);
    sendResponse(result);
    return true;
  }

  if (message.type === "CLICK_BY_TEXT") {
    const result = performClickByText(message.text || "");
    sendResponse(result);
    return true;
  }

  if (message.type === "IN_PAGE_SEARCH") {
    const success = performInPageSearch(message.query);
    sendResponse({ success });
    return true;
  }

  if (message.type === "IN_PAGE_SCROLL") {
    let delta = 600;
    if (message.direction === "cima") delta = -600;
    else if (message.direction === "topo") {
      window.scrollTo({ top: 0, behavior: "smooth" });
      sendResponse({ success: true, scrolled: "topo" });
      return true;
  } else if (message.direction === "fim") { // i18n-exempt: stable internal direction value
      window.scrollTo({ top: document.body.scrollHeight, behavior: "smooth" });
    sendResponse({ success: true, scrolled: "fim" }); // i18n-exempt: stable internal direction value
      return true;
    }
    window.scrollBy({ top: delta, behavior: "smooth" });
    sendResponse({ success: true, delta });
    return true;
  }
});

// Click the Nth visible element (ordinal: 1st, 2nd, 3rd, and so on)
function performOrdinalClick(targetType, index) {
  let candidates = [];

  if (targetType === "video" || window.location.hostname.includes("youtube.com")) {
// YouTube-specific targets for videos and thumbnails
    candidates = Array.from(document.querySelectorAll(
      "ytd-rich-item-renderer a#thumbnail, ytd-video-renderer a#thumbnail, ytd-video-renderer a#video-title, a#thumbnail, ytd-grid-video-renderer a#thumbnail"
    ));
    if (candidates.length === 0) {
      candidates = Array.from(document.querySelectorAll("a[href*='/watch']"));
    }
  }

  if (candidates.length === 0 && targetType === "button") {
    candidates = Array.from(document.querySelectorAll("button, [role='button'], input[type='button'], input[type='submit']"));
  }

  if (candidates.length === 0) {
// General search for visible links with an href
    candidates = Array.from(document.querySelectorAll("a[href]")).filter(a => {
      const href = a.getAttribute("href") || "";
      return href && !href.startsWith("#") && !href.startsWith("javascript:");
    });
  }

// Keep only elements visible in the DOM
  const visible = candidates.filter(isElementVisible);

  if (visible.length === 0) {
    return { success: false, reason: "No visible element was found on the page" };
  }

  const targetIndex = Math.min(Math.max(0, index), visible.length - 1);
  const targetElement = visible[targetIndex];

  return triggerElementClick(targetElement, `elemento ordinal #${targetIndex + 1}`);
}

// Click a button or link by its visible text
function performClickByText(text) {
  if (!text || text.length < 2) return { success: false, reason: "Search text is empty" };
  const targetNorm = normalizeText(text);

// Select buttons, links, and elements with the button role
  const elements = Array.from(document.querySelectorAll(
    "button, a, [role='button'], input[type='button'], input[type='submit'], [tabindex='0']"
  )).filter(isElementVisible);

  let bestMatch = null;
  let bestScore = 0;

  for (const el of elements) {
    const elText = normalizeText(el.innerText || el.textContent || el.getAttribute("aria-label") || el.getAttribute("title") || "");
    if (!elText) continue;

    if (elText === targetNorm) {
      bestMatch = el;
      bestScore = 100;
      break;
    }

    if (elText.includes(targetNorm)) {
      const score = targetNorm.length / elText.length * 80;
      if (score > bestScore) {
        bestScore = score;
        bestMatch = el;
      }
    }
  }

  if (bestMatch) {
    return triggerElementClick(bestMatch, `texto: "${text}"`);
  }

    return { success: false, reason: `No visible element with the text "${text}" was found.` };
}

// Dispatch real click events with a visual highlight animation
function triggerElementClick(element, description) {
  if (!element) return { success: false };

// Smoothly scroll to the element
  element.scrollIntoView({ behavior: "smooth", block: "center" });

// Brief green halo shows the user where ALR clicked
  highlightElement(element);

// Dispatch the full sequence of mouse events
  const mouseOpts = { bubbles: true, cancelable: true, view: window };
  element.dispatchEvent(new MouseEvent("mouseenter", mouseOpts));
  element.dispatchEvent(new MouseEvent("mouseover", mouseOpts));
  element.dispatchEvent(new MouseEvent("mousedown", mouseOpts));
  element.dispatchEvent(new MouseEvent("mouseup", mouseOpts));
  element.click();

  const titleOrText = (element.innerText || element.getAttribute("title") || element.getAttribute("aria-label") || description).trim().slice(0, 50);

  return {
    success: true,
    clicked_text: titleOrText,
    href: element.getAttribute("href") || null,
  };
}

// Efeito visual de destaque (Feedback imediato do ALR)
function highlightElement(el) {
  const origOutline = el.style.outline;
  const origBoxShadow = el.style.boxShadow;
  const origTransition = el.style.transition;

  el.style.transition = "all 0.2s ease";
  el.style.outline = "3px solid #10b981";
  el.style.boxShadow = "0 0 16px rgba(16, 185, 129, 0.8)";

  setTimeout(() => {
    el.style.outline = origOutline;
    el.style.boxShadow = origBoxShadow;
    el.style.transition = origTransition;
  }, 1200);
}

// Find and submit a native search field on the page
function performInPageSearch(query) {
  const searchSelectors = [
    'input[name="search_query"]', // YouTube
    'input#search',               // YouTube
    'textarea[name="q"]',         // Google
    'input[name="q"]',            // Google
    'input[type="search"]',       // Generic HTML5 search field
    'input[placeholder*="pesquisar" i]',
    'input[placeholder*="buscar" i]',
    'input[placeholder*="search" i]',
    'input[name*="search" i]',
  ];

  for (const selector of searchSelectors) {
    const input = document.querySelector(selector);
    if (input && isElementVisible(input)) {
      input.focus();
      input.value = query;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));

      // Tenta Enter
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", keyCode: 13, which: 13, bubbles: true }));
      input.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", keyCode: 13, which: 13, bubbles: true }));

      if (input.form) {
        input.form.submit();
      }

      return true;
    }
  }

  return false;
}

function isElementVisible(el) {
  if (!el || !el.getBoundingClientRect) return false;
  const rect = el.getBoundingClientRect();
  const style = window.getComputedStyle(el);
  return rect.width > 0 && rect.height > 0 && style.visibility !== "hidden" && style.display !== "none" && style.opacity !== "0";
}

function normalizeText(text) {
  return (text || "")
    .toLowerCase()
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .trim();
}
