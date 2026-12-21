// permission.js - Request microphone permission for ALR Voice

const btn = document.getElementById("btn-request-permission");
const statusEl = document.getElementById("status-msg");

async function askPermission() {
  statusEl.textContent = "Waiting for microphone permission in Chrome...";
  statusEl.className = "status-msg";

  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    // Stop media tracks to release the microphone for speech recognition
    stream.getTracks().forEach((track) => track.stop());

    statusEl.textContent = "✓ Microphone authorized successfully! Closing tab...";
    statusEl.className = "status-msg success";

    if (chrome.storage && chrome.storage.local) {
      await chrome.storage.local.set({ micPermissionGranted: true });
    }

    // Notify the side panel to start speech recognition immediately
    chrome.runtime.sendMessage({ type: "MIC_PERMITTED" });

    setTimeout(() => {
      window.close();
    }, 900);
  } catch (err) {
    console.error("Error requesting microphone access:", err);
    statusEl.textContent = "⚠️ Microphone access was denied or blocked in the browser.";
    statusEl.className = "status-msg";
  }
}

btn.addEventListener("click", askPermission);

// Try to trigger automatically when the tab opens
window.addEventListener("DOMContentLoaded", () => {
  setTimeout(() => {
    askPermission();
  }, 250);
});
