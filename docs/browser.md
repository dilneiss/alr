# Browser Runtime Architecture (alr-browser)

## 1. Overview

Phase 3 of ALR extends the autonomous runtime with the ability to **operate a real web application through a browser**, combining multimodal perception (structured DOM + visual captures), semantic target resolution and procedural learning with state self-verification.

```text
                      ALR RUNTIME (RUST)
                              │
               ┌──────────────┴──────────────┐
               ▼                             ▼
       Perception Engine              Memory & Skills
      (DOM / Visual State)           (SQLite + Qdrant)
               │                             │
               └──────────────┬──────────────┘
                              │
                        Policy Engine
                              │
                        BrowserAction
                              │
                              ▼
                        BrowserDriver
                   (Chromium CDP / Engine)
                              │
                              ▼
                 Customer Support Web App
                 (HTML/DOM / V1 & V2 UI)
                              │
                              ▼
                     New State / DOM
                              │
                              ▼
                     Self-Verification
                              │
                              ▼
                     Local Learning
```

---

## 2. `BrowserDriver` Abstraction and Sessions

The automation layer is decoupled through an asynchronous trait:

```rust
#[async_trait]
pub trait BrowserDriver: Send + Sync {
    async fn launch(&self, headless: bool) -> Result<BrowserSession>;
    async fn navigate(&self, session: &mut BrowserSession, url: &str) -> Result<()>;
    async fn click(&self, session: &BrowserSession, target: &BrowserTarget) -> Result<()>;
    async fn type_text(&self, session: &BrowserSession, target: &BrowserTarget, text: &str) -> Result<()>;
    async fn select(&self, session: &BrowserSession, target: &BrowserTarget, value: &str) -> Result<()>;
    async fn screenshot(&self, session: &BrowserSession) -> Result<RawImage>;
    async fn get_dom(&self, session: &BrowserSession) -> Result<DomSnapshot>;
    async fn evaluate_js(&self, session: &BrowserSession, expression: &str) -> Result<serde_json::Value>;
    async fn current_url(&self, session: &BrowserSession) -> Result<String>;
    async fn close(&self, session: &BrowserSession) -> Result<()>;
}
```

Native implementation:
* `ChromiumCdpDriver`: communication over the Chrome DevTools Protocol (CDP) and automation of real Chromium / Google Chrome instances (`C:\Program Files\Google\Chrome\Application\chrome.exe`).

---

## 3. Resilient Target Resolution (`BrowserTarget`)

The agent does not depend on fixed screen coordinates or fragile selectors. Interface elements are identified by:

```rust
pub enum BrowserTarget {
    Css(String),
    DomId(String),
    Text(String),
    Role(ByRole),           // Accessible role + accessible name (ARIA)
    Visual(VisualTarget),   // Bounding box + Confidence + Label
    Composite {
        primary: Box<BrowserTarget>,
        fallback: Box<BrowserTarget>,
    },
}
```

### Fallback Strategy
When a layout changes (e.g. migrating the WebApp from V1 to V2), `Composite` tries the accessible semantic target first (`role="button"`, `aria-label="Send reply"`). If it is missing, it automatically falls back to the configured secondary selector.

---

## 4. Page State (`BrowserState`) and Change Detection

The state is synthesized from a simplified DOM snapshot:
* `url`: the currently active URL.
* `title`: the document title.
* `visible_element_count`: number of visible nodes in the DOM.
* `interactive_element_count`: number of operable inputs, buttons, selects and links.
* `page_hash`: deterministic 64-bit hash computed over the URL, title and visible elements with their values.
* `alert_or_toast_present`: presence and text content of alert boxes or toast notifications.

### State-Based Success Criterion
A click or form submission is only considered a **success** when the execution triggers an observable state transition:
$$\text{State Changed} = (\text{initial\_page\_hash} \neq \text{new\_page\_hash}) \lor (\text{initial\_url} \neq \text{new\_url})$$
Clicking an inoperative or locked button is immediately classified as a failure.
