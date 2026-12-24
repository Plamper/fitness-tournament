/* Progressive-enhancement UI helpers for Fitness Tournament.
 * Keeps +/- steppers, presets, exercise pills, Hang stopwatch, and quest filters
 * instant (0ms) while HTMX + Askama handle all scoring previews and persistence.
 */
(function () {
  "use strict";

  var holdTimer = null;
  var holdInterval = null;
  var hangInterval = null;
  var hangStartedAt = 0;
  var hangElapsedBase = 0;
  var hangRunning = false;
  var LOG_COOLDOWN_MS = 2200;
  var LOG_ERROR_MS = 3000;
  var REST_TIMER_KEY = "ft_rest_timer";
  var restTickTimer = null;
  var logCooldownTimer = null;
  var logErrorTimer = null;
  var logCooldownActive = false;
  var logInFlight = false;
  var deferredInstallPrompt = null;
  var PWA_DISMISS_KEY = "ft_pwa_dismissed";
  var PUSH_DISMISS_KEY = "ft_push_dismissed";
  var pushState = {
    configured: false,
    publicKey: null,
    subscribed: false,
    iosNeedsInstall: false,
    busy: false,
  };

  function isPwaStandalone() {
    return (
      (window.matchMedia && window.matchMedia("(display-mode: standalone)").matches) ||
      window.navigator.standalone === true
    );
  }

  function isIosDevice() {
    var ua = navigator.userAgent || "";
    return (
      /iPad|iPhone|iPod/.test(ua) ||
      (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1)
    );
  }

  function isPwaBannerDismissed() {
    try {
      return window.localStorage.getItem(PWA_DISMISS_KEY) === "1";
    } catch (_err) {
      return false;
    }
  }

  function setPwaBannerDismissed() {
    try {
      window.localStorage.setItem(PWA_DISMISS_KEY, "1");
    } catch (_err) {
      /* ignore storage errors in private mode */
    }
  }

  function isPushBannerDismissed() {
    try {
      return window.localStorage.getItem(PUSH_DISMISS_KEY) === "1";
    } catch (_err) {
      return false;
    }
  }

  function setPushBannerDismissed() {
    try {
      window.localStorage.setItem(PUSH_DISMISS_KEY, "1");
    } catch (_err) {
      /* ignore storage errors in private mode */
    }
  }

  function urlBase64ToUint8Array(base64String) {
    var padding = "=".repeat((4 - (base64String.length % 4)) % 4);
    var base64 = (base64String + padding).replace(/-/g, "+").replace(/_/g, "/");
    var rawData = window.atob(base64);
    var out = new Uint8Array(rawData.length);
    for (var i = 0; i < rawData.length; i++) {
      out[i] = rawData.charCodeAt(i);
    }
    return out;
  }

  function refreshPushUI() {
    var menuBtns = document.querySelectorAll("[data-push-toggle]");
    var banner = document.getElementById("push-optin-banner");
    var canShowMenu =
      pushState.configured &&
      (pushState.iosNeedsInstall ||
        ("serviceWorker" in navigator &&
          "PushManager" in window &&
          "Notification" in window));

    for (var i = 0; i < menuBtns.length; i++) {
      var btn = menuBtns[i];
      btn.hidden = !canShowMenu;
      btn.disabled = pushState.busy;
      var lbl = btn.querySelector("[data-push-menu-label]");
      if (lbl) {
        if (pushState.iosNeedsInstall) {
          lbl.textContent = "Notifications (Install PWA)";
        } else if (pushState.busy) {
          lbl.textContent = "Updating Notifications…";
        } else if (pushState.subscribed) {
          lbl.textContent = "Notifications: On";
        } else if (
          "Notification" in window &&
          Notification.permission === "denied"
        ) {
          lbl.textContent = "Notifications Blocked";
        } else {
          lbl.textContent = "Enable Notifications";
        }
      }
      btn.classList.toggle("is-active", pushState.subscribed);
    }

    if (banner) {
      var denied =
        "Notification" in window && Notification.permission === "denied";
      var showBanner =
        canShowMenu &&
        !pushState.iosNeedsInstall &&
        !pushState.subscribed &&
        !denied &&
        !isPushBannerDismissed();
      banner.hidden = !showBanner;
    }
  }

  function initPushNotifications() {
    if (
      !document.body ||
      document.body.getAttribute("data-auth-linked") !== "1"
    ) {
      return;
    }
    fetch("/push/config", { credentials: "same-origin" })
      .then(function (resp) {
        if (!resp.ok) return null;
        return resp.json();
      })
      .then(function (cfg) {
        if (!cfg || !cfg.configured || !cfg.public_key) {
          return;
        }
        pushState.configured = true;
        pushState.publicKey = cfg.public_key;

        if (isIosDevice() && !isPwaStandalone()) {
          pushState.iosNeedsInstall = true;
          refreshPushUI();
          return;
        }

        if (
          !("serviceWorker" in navigator) ||
          !("PushManager" in window) ||
          !("Notification" in window)
        ) {
          return;
        }

        return navigator.serviceWorker.ready.then(function (reg) {
          return reg.pushManager.getSubscription().then(function (sub) {
            pushState.subscribed = Boolean(sub);
            refreshPushUI();
          });
        });
      })
      .catch(function () {
        /* ignore push init errors when offline or unsupported */
      });
  }

  function subscribeToPush() {
    if (!pushState.configured || !pushState.publicKey || pushState.busy) return;
    if (pushState.iosNeedsInstall) {
      openIosInstallDialog();
      return;
    }
    if (!("Notification" in window) || !("serviceWorker" in navigator)) return;
    if (Notification.permission === "denied") {
      window.alert(
        "Notifications are blocked for this site in your browser settings. Re-enable them in site settings to receive 21:30 daily win and streak alerts."
      );
      return;
    }

    pushState.busy = true;
    refreshPushUI();

    Notification.requestPermission()
      .then(function (perm) {
        if (perm !== "granted") {
          return null;
        }
        return navigator.serviceWorker.ready.then(function (reg) {
          return reg.pushManager.getSubscription().then(function (existing) {
            if (existing) return existing;
            return reg.pushManager.subscribe({
              userVisibleOnly: true,
              applicationServerKey: urlBase64ToUint8Array(pushState.publicKey),
            });
          });
        });
      })
      .then(function (sub) {
        if (!sub) return;
        var json = sub.toJSON();
        return fetch("/push/subscribe", {
          method: "POST",
          credentials: "same-origin",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            endpoint: json.endpoint,
            keys: json.keys,
          }),
        }).then(function (resp) {
          if (resp.ok) {
            pushState.subscribed = true;
          } else {
            return sub.unsubscribe().catch(function () {});
          }
        });
      })
      .catch(function () {
        /* ignore subscription errors (e.g. user cancelled) */
      })
      .then(function () {
        pushState.busy = false;
        refreshPushUI();
      });
  }

  function unsubscribeFromPush() {
    if (pushState.busy || !("serviceWorker" in navigator)) return;
    pushState.busy = true;
    refreshPushUI();

    navigator.serviceWorker.ready
      .then(function (reg) {
        return reg.pushManager.getSubscription();
      })
      .then(function (sub) {
        if (!sub) {
          pushState.subscribed = false;
          return;
        }
        var endpoint = sub.endpoint;
        return sub
          .unsubscribe()
          .catch(function () {})
          .then(function () {
            return fetch("/push/unsubscribe", {
              method: "POST",
              credentials: "same-origin",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ endpoint: endpoint }),
            });
          })
          .then(function () {
            pushState.subscribed = false;
            setPushBannerDismissed();
          });
      })
      .catch(function () {
        /* ignore unsubscribe errors */
      })
      .then(function () {
        pushState.busy = false;
        refreshPushUI();
      });
  }

  function togglePushNotifications() {
    var openMenus = document.querySelectorAll("details.nav-more[open]");
    for (var i = 0; i < openMenus.length; i++) {
      openMenus[i].removeAttribute("open");
    }
    if (pushState.subscribed) {
      unsubscribeFromPush();
    } else {
      subscribeToPush();
    }
  }

  function closeIosInstallDialog() {
    var dlg = document.getElementById("pwa-ios-dialog");
    if (!dlg) return;
    if (typeof dlg.close === "function" && dlg.open) {
      dlg.close();
    } else {
      dlg.removeAttribute("open");
    }
  }

  function openIosInstallDialog() {
    var dlg = document.getElementById("pwa-ios-dialog");
    if (!dlg) return;
    if (typeof dlg.showModal === "function") {
      if (!dlg.open) dlg.showModal();
    } else {
      dlg.setAttribute("open", "open");
    }
  }

  function refreshPwaInstallUI() {
    var standalone = isPwaStandalone();
    var canInstall = !standalone && (Boolean(deferredInstallPrompt) || isIosDevice());
    var menuBtns = document.querySelectorAll(".nav-more-menu [data-pwa-install]");
    for (var i = 0; i < menuBtns.length; i++) {
      menuBtns[i].hidden = !canInstall;
    }
    var banner = document.getElementById("pwa-install-banner");
    if (banner) {
      banner.hidden = !canInstall || isPwaBannerDismissed();
    }
    if (standalone) {
      closeIosInstallDialog();
    }
  }

  function triggerPwaInstall() {
    var openMenus = document.querySelectorAll("details.nav-more[open]");
    for (var i = 0; i < openMenus.length; i++) {
      openMenus[i].removeAttribute("open");
    }
    if (deferredInstallPrompt) {
      var promptEvent = deferredInstallPrompt;
      deferredInstallPrompt = null;
      promptEvent.prompt();
      if (promptEvent.userChoice && typeof promptEvent.userChoice.then === "function") {
        promptEvent.userChoice.then(function () {
          refreshPwaInstallUI();
        });
      } else {
        refreshPwaInstallUI();
      }
      return;
    }
    if (isIosDevice() && !isPwaStandalone()) {
      openIosInstallDialog();
    }
  }

  if ("serviceWorker" in navigator) {
    window.addEventListener("load", function () {
      navigator.serviceWorker.register("/sw.js").catch(function () {
        /* ignore registration errors on unsupported origins */
      });
    });
  }

  window.addEventListener("beforeinstallprompt", function (e) {
    e.preventDefault();
    deferredInstallPrompt = e;
    refreshPwaInstallUI();
  });

  window.addEventListener("appinstalled", function () {
    deferredInstallPrompt = null;
    refreshPwaInstallUI();
  });

  if (window.matchMedia) {
    var standaloneMq = window.matchMedia("(display-mode: standalone)");
    if (typeof standaloneMq.addEventListener === "function") {
      standaloneMq.addEventListener("change", refreshPwaInstallUI);
    }
  }

  refreshPwaInstallUI();
  initPushNotifications();

  function formatCleanNumber(val, decimals) {
    var factor = Math.pow(10, decimals);
    var rounded = Math.round(val * factor) / factor;
    if (Object.is(rounded, -0)) rounded = 0;
    return String(rounded);
  }

  function parseNumInput(raw) {
    if (raw === null || raw === undefined) return NaN;
    var s = String(raw).trim().replace(",", ".");
    if (!s) return NaN;
    return parseFloat(s);
  }

  function clampNumber(val, input) {
    var minAttr = input.getAttribute("min");
    var maxAttr = input.getAttribute("max");
    var n = Math.round(val * 100) / 100;
    if (minAttr !== null && minAttr !== "") {
      var mn = parseFloat(minAttr);
      if (!isNaN(mn) && n < mn) n = mn;
    }
    if (maxAttr !== null && maxAttr !== "") {
      var mx = parseFloat(maxAttr);
      if (!isNaN(mx) && n > mx) n = mx;
    }
    if (Object.is(n, -0)) n = 0;
    return n;
  }

  function emitInput(el) {
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function syncSetPills(val) {
    var v = String(val);
    var pills = document.querySelectorAll('[data-set-target="#sets"]');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle("is-selected", pills[i].getAttribute("data-set-value") === v);
    }
  }

  function currentLoadMode() {
    var modeInput = document.getElementById("load_mode");
    return modeInput && modeInput.value === "kg" ? "kg" : "pct";
  }

  function isMachineMode() {
    var tray = document.getElementById("load-tray");
    return Boolean(tray && tray.getAttribute("data-machine-mode") === "1");
  }

  function saveLoadPrefs(params) {
    var tray = document.getElementById("load-tray");
    if (!tray || tray.getAttribute("data-is-own-athlete") !== "1") return;
    var body = new URLSearchParams();
    if (params.load_mode && !isMachineMode()) {
      body.set("load_mode", params.load_mode);
    }
    if (Object.prototype.hasOwnProperty.call(params, "bodyweight_kg")) {
      body.set("bodyweight_kg", params.bodyweight_kg);
    }
    if (!body.toString()) return;
    fetch("/partials/load-prefs", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString(),
    }).catch(function () {
      /* ignore offline preference sync errors */
    });
  }

  function syncLoadUI(source) {
    var mode = currentLoadMode();
    var pctInput = document.getElementById("added_load_pct");
    var kgInput = document.getElementById("added_load_kg");
    var bwInput = document.getElementById("bodyweight_kg");
    var computedEl = document.querySelector("[data-load-computed]");
    var toggle = document.querySelector("[data-load-toggle]");

    var bw = bwInput ? parseNumInput(bwInput.value) : NaN;
    var hasBw = !isNaN(bw) && bw > 0;
    var pct = pctInput ? parseNumInput(pctInput.value) : 0;
    if (isNaN(pct) || pct < 0) pct = 0;
    var kg = kgInput ? parseNumInput(kgInput.value) : 0;
    if (isNaN(kg) || kg < 0) kg = 0;

    if (source === "kg") {
      if (kg > 0 && hasBw) {
        pct = (kg / bw) * 100;
        if (pctInput) pctInput.value = formatCleanNumber(pct, 1);
      } else {
        pct = 0;
        if (pctInput) pctInput.value = "0";
      }
    } else if (source === "pct") {
      if (hasBw) {
        kg = (pct / 100) * bw;
        if (kgInput) kgInput.value = formatCleanNumber(kg, 1);
      }
    }

    var pctStr = formatCleanNumber(pct, 1);
    var kgStr = formatCleanNumber(kg, 2);

    var pills = document.querySelectorAll('[data-set-target="#added_load_pct"]');
    for (var i = 0; i < pills.length; i++) {
      var pillVal = parseFloat(pills[i].getAttribute("data-set-value") || "0");
      pills[i].classList.toggle("is-selected", Math.abs(pct - pillVal) < 1e-6);
    }

    if (computedEl) {
      var machineMode = isMachineMode();
      computedEl.hidden = mode !== "kg";
      if (mode === "kg") {
        if (kg > 0 && hasBw) {
          computedEl.textContent = (machineMode ? "= " : "= +") + pctStr + "% BW";
          computedEl.classList.remove("is-warn");
        } else if (kg > 0 && !hasBw) {
          computedEl.textContent = "Enter bodyweight";
          computedEl.classList.add("is-warn");
        } else if (machineMode) {
          computedEl.textContent = "Enter weight";
          computedEl.classList.add("is-warn");
        } else {
          computedEl.textContent = "= 0% BW";
          computedEl.classList.remove("is-warn");
        }
      }
    }

    if (toggle) {
      var isActive = mode === "kg" ? kg > 0 : pct > 0;
      toggle.classList.toggle("is-active", isActive);
      var lbl = toggle.querySelector("[data-load-badge]");
      if (lbl) {
        if (mode === "kg") {
          if (kg > 0 && hasBw) {
            lbl.textContent = "Load: +" + kgStr + " kg (" + pctStr + "%)";
          } else if (kg > 0) {
            lbl.textContent = "Load: +" + kgStr + " kg";
          } else {
            lbl.textContent = "+ Load";
          }
        } else {
          lbl.textContent = pct > 0 ? "Load: +" + pctStr + "%" : "+ Load";
        }
      }
    }
  }

  function switchLoadMode(nextMode) {
    if (nextMode !== "pct" && nextMode !== "kg") return;
    var modeInput = document.getElementById("load_mode");
    if (!modeInput) return;
    var prevMode = currentLoadMode();
    if (prevMode === nextMode) return;

    var pctInput = document.getElementById("added_load_pct");
    var kgInput = document.getElementById("added_load_kg");
    var bwInput = document.getElementById("bodyweight_kg");
    var bw = bwInput ? parseNumInput(bwInput.value) : NaN;
    var hasBw = !isNaN(bw) && bw > 0;

    if (nextMode === "kg") {
      var pct = pctInput ? parseNumInput(pctInput.value) : 0;
      if (!isNaN(pct) && pct >= 0 && hasBw && kgInput) {
        kgInput.value = formatCleanNumber((pct / 100) * bw, 1);
      }
    } else {
      var kg = kgInput ? parseNumInput(kgInput.value) : 0;
      if (!isNaN(kg) && kg >= 0 && hasBw && pctInput) {
        pctInput.value = formatCleanNumber((kg / bw) * 100, 1);
      }
    }

    modeInput.value = nextMode;

    var modeBtns = document.querySelectorAll("[data-load-mode-btn]");
    for (var i = 0; i < modeBtns.length; i++) {
      var isOn = modeBtns[i].getAttribute("data-load-mode-btn") === nextMode;
      modeBtns[i].classList.toggle("is-selected", isOn);
      modeBtns[i].setAttribute("aria-pressed", String(isOn));
    }

    var panels = document.querySelectorAll("[data-load-panel]");
    for (var j = 0; j < panels.length; j++) {
      panels[j].hidden = panels[j].getAttribute("data-load-panel") !== nextMode;
    }

    syncLoadUI("init");
    saveLoadPrefs({ load_mode: nextMode });
    modeInput.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function syncRepPresets(val) {
    var v = String(val);
    var pills = document.querySelectorAll('[data-set-target="#reps"]');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle("is-selected", pills[i].getAttribute("data-set-value") === v);
    }
  }

  function findExerciseOption(exName) {
    var select = document.getElementById("exercise");
    if (!select || !select.options) return null;
    for (var i = 0; i < select.options.length; i++) {
      if (select.options[i].value === exName) {
        return select.options[i];
      }
    }
    return null;
  }

  function syncExerciseUI(exName) {
    var selectedOpt = findExerciseOption(exName);
    var isIsometric = selectedOpt
      ? selectedOpt.getAttribute("data-isometric") === "1"
      : exName === "Hang (sec)";
    var formCue = selectedOpt
      ? (selectedOpt.getAttribute("data-form-cue") || "").trim()
      : "";
    var rawGuideUrl = selectedOpt
      ? (selectedOpt.getAttribute("data-guide-url") || "").trim()
      : "";
    var guideUrl = /^https?:\/\//i.test(rawGuideUrl) ? rawGuideUrl : "";

    var pills = document.querySelectorAll("[data-select-exercise]");
    for (var i = 0; i < pills.length; i++) {
      var active = pills[i].getAttribute("data-select-exercise") === exName;
      pills[i].classList.toggle("is-selected", active);
      pills[i].setAttribute("aria-pressed", active ? "true" : "false");
    }

    var repsLabel = document.querySelector("[data-reps-label]");
    if (repsLabel) {
      repsLabel.textContent = isIsometric ? "Seconds" : "Reps";
    }

    var repStepper = document.querySelector("[data-rep-stepper]");
    if (repStepper) {
      var bigMinus = repStepper.querySelector('[data-step-slot="big-minus"]');
      var smMinus = repStepper.querySelector('[data-step-slot="small-minus"]');
      var smPlus = repStepper.querySelector('[data-step-slot="small-plus"]');
      var bigPlus = repStepper.querySelector('[data-step-slot="big-plus"]');
      if (bigMinus && smMinus && smPlus && bigPlus) {
        if (isIsometric) {
          bigMinus.setAttribute("data-step", "-10");
          bigMinus.textContent = "−10";
          smMinus.setAttribute("data-step", "-5");
          smMinus.textContent = "−5";
          smPlus.setAttribute("data-step", "5");
          smPlus.textContent = "+5";
          bigPlus.setAttribute("data-step", "10");
          bigPlus.textContent = "+10";
        } else {
          bigMinus.setAttribute("data-step", "-5");
          bigMinus.textContent = "−5";
          smMinus.setAttribute("data-step", "-1");
          smMinus.textContent = "−1";
          smPlus.setAttribute("data-step", "1");
          smPlus.textContent = "+1";
          bigPlus.setAttribute("data-step", "5");
          bigPlus.textContent = "+5";
        }
      }
    }

    var timerBar = document.getElementById("hang-timer-bar");
    if (timerBar) {
      timerBar.hidden = !isIsometric;
      if (!isIsometric && hangRunning) {
        stopHangTimer(false);
      }
    }

    var guideBox = document.getElementById("exercise-guide-box");
    if (guideBox) {
      guideBox.hidden = !formCue && !guideUrl;
      var cueEl = guideBox.querySelector("[data-exercise-form-cue]");
      if (cueEl) {
        cueEl.textContent = formCue;
        cueEl.hidden = !formCue;
      }
      var linkEl = guideBox.querySelector("[data-exercise-guide-link]");
      if (linkEl) {
        if (guideUrl) {
          linkEl.setAttribute("href", guideUrl);
          linkEl.hidden = false;
        } else {
          linkEl.removeAttribute("href");
          linkEl.hidden = true;
        }
      }
    }
  }

  function applyStep(btn) {
    var sel = btn.getAttribute("data-step-target");
    var delta = parseFloat(btn.getAttribute("data-step") || "0");
    if (!sel || isNaN(delta) || delta === 0) return;
    var input = document.querySelector(sel);
    if (!input) return;
    var cur = parseNumInput(input.value);
    if (isNaN(cur)) cur = 0;
    var next = clampNumber(cur + delta, input);
    var nextStr = String(next);
    if (nextStr !== String(input.value)) {
      input.value = nextStr;
      if (sel === "#sets") syncSetPills(next);
      if (sel === "#added_load_pct") syncLoadUI("pct");
      if (sel === "#added_load_kg") syncLoadUI("kg");
      if (sel === "#reps") syncRepPresets(next);
      emitInput(input);
    }
  }

  function clearHold() {
    if (holdTimer) {
      clearTimeout(holdTimer);
      holdTimer = null;
    }
    if (holdInterval) {
      clearInterval(holdInterval);
      holdInterval = null;
    }
  }

  function formatElapsed(sec) {
    if (sec >= 60) {
      var m = Math.floor(sec / 60);
      var s = sec % 60;
      return m + "m " + (s < 10 ? "0" : "") + s + "s";
    }
    return sec + "s";
  }

  function renderHangDisplay(sec) {
    var disp = document.querySelector("[data-hang-display]");
    if (disp) disp.textContent = formatElapsed(sec);
  }

  function currentHangSeconds() {
    if (!hangRunning) return hangElapsedBase;
    return hangElapsedBase + Math.floor((Date.now() - hangStartedAt) / 1000);
  }

  function setHangButton(toggleBtn, iconId, label, running) {
    if (!toggleBtn) return;
    toggleBtn.innerHTML =
      '<svg class="icon" aria-hidden="true"><use href="#' + iconId + '"/></svg>' +
      "<span>" + label + "</span>";
    toggleBtn.classList.toggle("is-running", running);
  }

  function startHangTimer() {
    if (hangRunning) return;
    hangRunning = true;
    hangStartedAt = Date.now();
    var toggleBtn = document.querySelector("[data-hang-toggle]");
    setHangButton(toggleBtn, "icon-stop", "Stop & Fill", true);
    renderHangDisplay(currentHangSeconds());
    hangInterval = setInterval(function () {
      var sec = currentHangSeconds();
      renderHangDisplay(sec);
    }, 250);
  }

  function stopHangTimer(fillReps) {
    var sec = currentHangSeconds();
    hangRunning = false;
    hangElapsedBase = sec;
    if (hangInterval) {
      clearInterval(hangInterval);
      hangInterval = null;
    }
    var toggleBtn = document.querySelector("[data-hang-toggle]");
    setHangButton(toggleBtn, "icon-play", sec > 0 ? "Resume" : "Start Timer", false);
    renderHangDisplay(sec);
    if (fillReps && sec >= 1) {
      var repsInput = document.getElementById("reps");
      if (repsInput) {
        repsInput.value = String(sec);
        syncRepPresets(sec);
        emitInput(repsInput);
      }
    }
  }

  function resetHangTimer() {
    if (hangInterval) {
      clearInterval(hangInterval);
      hangInterval = null;
    }
    hangRunning = false;
    hangElapsedBase = 0;
    hangStartedAt = 0;
    var toggleBtn = document.querySelector("[data-hang-toggle]");
    setHangButton(toggleBtn, "icon-play", "Start Timer", false);
    renderHangDisplay(0);
  }

  /* Press-and-hold support for stepper buttons */
  document.addEventListener("pointerdown", function (e) {
    var btn = e.target.closest("[data-step-target]");
    if (!btn || e.button > 0) return;
    clearHold();
    applyStep(btn);
    btn.setAttribute("data-held-fired", "1");
    holdTimer = setTimeout(function () {
      holdInterval = setInterval(function () {
        applyStep(btn);
      }, 80);
    }, 350);
  });

  document.addEventListener("pointerup", clearHold);
  document.addEventListener("pointercancel", clearHold);
  document.addEventListener("pointerleave", function (e) {
    if (e.target && e.target.closest && e.target.closest("[data-step-target]")) {
      clearHold();
    }
  }, true);

  var savedEmomAthleteFilter = "";
  var savedEmomExerciseFilter = "";

  function applyEmomRecordFilters(restoreSaved) {
    var athSel = document.getElementById("emom-filter-athlete");
    var exSel = document.getElementById("emom-filter-exercise");
    var body = document.getElementById("emom-records-body");
    if (!body) return;

    if (restoreSaved) {
      if (athSel && savedEmomAthleteFilter) {
        for (var a = 0; a < athSel.options.length; a++) {
          if (athSel.options[a].value === savedEmomAthleteFilter) {
            athSel.value = savedEmomAthleteFilter;
            break;
          }
        }
      }
      if (exSel && savedEmomExerciseFilter) {
        for (var x = 0; x < exSel.options.length; x++) {
          if (exSel.options[x].value === savedEmomExerciseFilter) {
            exSel.value = savedEmomExerciseFilter;
            break;
          }
        }
      }
    }

    var athVal = athSel ? athSel.value || "" : "";
    var exVal = exSel ? exSel.value || "" : "";
    savedEmomAthleteFilter = athVal;
    savedEmomExerciseFilter = exVal;

    var rows = body.querySelectorAll("tr[data-emom-athlete]");
    var visible = 0;
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var matchAth = !athVal || row.getAttribute("data-emom-athlete") === athVal;
      var matchEx = !exVal || row.getAttribute("data-emom-exercise") === exVal;
      var show = matchAth && matchEx;
      row.hidden = !show;
      if (show) {
        visible += 1;
        var rankCell = row.querySelector(".emom-rank");
        if (rankCell) {
          rankCell.textContent = String(visible);
          if (rankCell.classList) {
            rankCell.classList.toggle("is-top", visible === 1);
          }
        }
      }
    }

    var countEl = document.getElementById("emom-records-count");
    if (countEl) {
      countEl.textContent = String(visible);
    }
    var emptyRow = document.getElementById("emom-empty-filtered");
    if (emptyRow) {
      emptyRow.hidden = visible > 0;
    }
    var clearBtn = document.getElementById("emom-filter-clear");
    if (clearBtn) {
      clearBtn.hidden = !athVal && !exVal;
    }
  }

  function nextSortDir(currentDir, sortType) {
    if (sortType === "text") {
      if (currentDir === "asc") return "desc";
      if (currentDir === "desc") return "none";
      return "asc";
    }
    if (currentDir === "desc") return "asc";
    if (currentDir === "asc") return "none";
    return "desc";
  }

  function sortTableByButton(btn) {
    var th = btn.closest("th");
    var table = btn.closest("table[data-sortable-table]");
    if (!th || !table) return;
    var tbody = table.querySelector("tbody");
    if (!tbody) return;
    var colIdx = parseInt(btn.getAttribute("data-sort-col"), 10);
    if (isNaN(colIdx)) return;
    var sortType = btn.getAttribute("data-sort-type") || "num";
    var nextDir = nextSortDir(th.getAttribute("data-sort-dir") || "none", sortType);

    var headers = table.querySelectorAll("thead th");
    for (var h = 0; h < headers.length; h++) {
      headers[h].setAttribute("data-sort-dir", "none");
      headers[h].setAttribute("aria-sort", "none");
      var ind = headers[h].querySelector(".sort-indicator");
      if (ind) ind.textContent = "";
    }

    th.setAttribute("data-sort-dir", nextDir);
    if (nextDir === "desc") {
      th.setAttribute("aria-sort", "descending");
    } else if (nextDir === "asc") {
      th.setAttribute("aria-sort", "ascending");
    } else {
      th.setAttribute("aria-sort", "none");
    }
    var activeInd = th.querySelector(".sort-indicator");
    if (activeInd) {
      activeInd.textContent = nextDir === "desc" ? "▼" : nextDir === "asc" ? "▲" : "";
    }

    var rowList = tbody.querySelectorAll("tr");
    var rows = [];
    for (var r = 0; r < rowList.length; r++) {
      rows.push(rowList[r]);
    }

    rows.sort(function (rowA, rowB) {
      var origA = parseInt(rowA.getAttribute("data-orig-index"), 10);
      var origB = parseInt(rowB.getAttribute("data-orig-index"), 10);
      var tie = (isNaN(origA) ? 0 : origA) - (isNaN(origB) ? 0 : origB);
      if (nextDir === "none") return tie;

      var cellA = rowA.children[colIdx];
      var cellB = rowB.children[colIdx];
      var rawA = cellA ? cellA.getAttribute("data-sort-value") : null;
      var rawB = cellB ? cellB.getAttribute("data-sort-value") : null;

      if (sortType === "num") {
        var numA = rawA !== null && rawA !== "" ? parseFloat(rawA) : NaN;
        var numB = rawB !== null && rawB !== "" ? parseFloat(rawB) : NaN;
        var hasA = isFinite(numA);
        var hasB = isFinite(numB);
        if (!hasA && !hasB) return tie;
        if (!hasA) return 1;
        if (!hasB) return -1;
        var diff = nextDir === "desc" ? numB - numA : numA - numB;
        return diff !== 0 ? diff : tie;
      }

      var textA = (rawA || (cellA ? cellA.textContent : "") || "").trim().toLowerCase();
      var textB = (rawB || (cellB ? cellB.textContent : "") || "").trim().toLowerCase();
      var cmp = textA.localeCompare(textB);
      if (cmp === 0) return tie;
      return nextDir === "desc" ? -cmp : cmp;
    });

    var frag = document.createDocumentFragment();
    for (var i = 0; i < rows.length; i++) {
      frag.appendChild(rows[i]);
    }
    tbody.appendChild(frag);
  }

  function logsFormHasAnyFilter() {
    var athlete = document.getElementById("f_athlete");
    var entryType = document.getElementById("f_type");
    var query = document.getElementById("f_q");
    var from = document.getElementById("f_from");
    var to = document.getElementById("f_to");
    if (athlete && athlete.value !== "" && athlete.value !== "0") return true;
    if (entryType && entryType.value !== "") return true;
    if (query && String(query.value || "").trim() !== "") return true;
    if (from && from.value !== "") return true;
    if (to && to.value !== "") return true;
    return false;
  }

  function syncLogsClearButton() {
    var clearBtn = document.getElementById("logs-clear-filters-btn");
    if (!clearBtn) return;
    clearBtn.hidden = !logsFormHasAnyFilter();
  }

  document.addEventListener("click", function (e) {
    /* Close nav-more popover when clicking outside */
    var openMenus = document.querySelectorAll("details.nav-more[open]");
    for (var i = 0; i < openMenus.length; i++) {
      if (!openMenus[i].contains(e.target)) {
        openMenus[i].removeAttribute("open");
      }
    }

    var emomClearBtn = e.target.closest("[data-emom-filter-clear]");
    if (emomClearBtn) {
      var athSel = document.getElementById("emom-filter-athlete");
      var exSel = document.getElementById("emom-filter-exercise");
      if (athSel) athSel.value = "";
      if (exSel) exSel.value = "";
      applyEmomRecordFilters(false);
      return;
    }

    var sortBtn = e.target.closest("table[data-sortable-table] button.sort-th-btn");
    if (sortBtn) {
      sortTableByButton(sortBtn);
      return;
    }

    var clearFiltersBtn = e.target.closest("[data-logs-clear-filters]");
    if (clearFiltersBtn) {
      var logsForm = document.getElementById("logs-filter-form");
      var athlete = document.getElementById("f_athlete");
      var entryType = document.getElementById("f_type");
      var query = document.getElementById("f_q");
      var from = document.getElementById("f_from");
      var to = document.getElementById("f_to");
      if (athlete) athlete.value = "0";
      if (entryType) entryType.value = "";
      if (query) query.value = "";
      if (from) from.value = "";
      if (to) to.value = "";
      syncLogsClearButton();
      if (
        window.location &&
        window.location.search &&
        window.history &&
        typeof window.history.replaceState === "function"
      ) {
        window.history.replaceState(null, "", window.location.pathname);
      }
      if (logsForm) {
        if (window.htmx && typeof window.htmx.trigger === "function") {
          window.htmx.trigger(logsForm, "submit");
        } else {
          logsForm.submit();
        }
      }
      return;
    }

    /* Keyboard/accessibility fallback for stepper click (avoid double-fire after pointerdown) */
    var stepBtn = e.target.closest("[data-step-target]");
    if (stepBtn) {
      if (stepBtn.getAttribute("data-held-fired") === "1") {
        stepBtn.removeAttribute("data-held-fired");
      } else {
        applyStep(stepBtn);
      }
      return;
    }

    /* Instant preset / segmented pill click */
    var setBtn = e.target.closest("[data-set-target][data-set-value]");
    if (setBtn) {
      var sel = setBtn.getAttribute("data-set-target");
      var val = setBtn.getAttribute("data-set-value");
      var input = document.querySelector(sel);
      if (input) {
        var parsedVal = parseNumInput(val);
        var next = clampNumber(isNaN(parsedVal) ? 0 : parsedVal, input);
        input.value = String(next);
        if (sel === "#sets") syncSetPills(next);
        if (sel === "#added_load_pct") syncLoadUI("pct");
        if (sel === "#reps") syncRepPresets(next);
        emitInput(input);
      }
      return;
    }

    /* Quick exercise pill */
    var exBtn = e.target.closest("[data-select-exercise]");
    if (exBtn) {
      var exName = exBtn.getAttribute("data-select-exercise");
      var select = document.getElementById("exercise");
      if (select && exName) {
        select.value = exName;
        syncExerciseUI(exName);
        select.dispatchEvent(new Event("change", { bubbles: true }));
      }
      return;
    }

    /* Load tray toggle */
    var loadToggle = e.target.closest("[data-load-toggle]");
    if (loadToggle) {
      var tray = document.getElementById("load-tray");
      if (tray) {
        var nextHidden = !tray.hidden;
        tray.hidden = nextHidden;
        loadToggle.setAttribute("aria-expanded", String(!nextHidden));
      }
      return;
    }

    /* Load mode toggle (% BW vs Weight kg) */
    var loadModeBtn = e.target.closest("[data-load-mode-btn]");
    if (loadModeBtn) {
      switchLoadMode(loadModeBtn.getAttribute("data-load-mode-btn"));
      return;
    }

    /* Hang stopwatch buttons */
    var hangToggle = e.target.closest("[data-hang-toggle]");
    if (hangToggle) {
      if (hangRunning) {
        stopHangTimer(true);
      } else {
        startHangTimer();
      }
      return;
    }
    var hangReset = e.target.closest("[data-hang-reset]");
    if (hangReset) {
      resetHangTimer();
      return;
    }

    /* PWA install & iOS helper dialog */
    var pwaInstallBtn = e.target.closest("[data-pwa-install]");
    if (pwaInstallBtn) {
      triggerPwaInstall();
      return;
    }
    var pwaDismissBtn = e.target.closest("[data-pwa-dismiss]");
    if (pwaDismissBtn) {
      setPwaBannerDismissed();
      refreshPwaInstallUI();
      return;
    }
    var pushEnableBtn = e.target.closest("[data-push-enable]");
    if (pushEnableBtn) {
      subscribeToPush();
      return;
    }
    var pushToggleBtn = e.target.closest("[data-push-toggle]");
    if (pushToggleBtn) {
      togglePushNotifications();
      return;
    }
    var pushDismissBtn = e.target.closest("[data-push-dismiss]");
    if (pushDismissBtn) {
      setPushBannerDismissed();
      refreshPushUI();
      return;
    }
    var pwaCloseBtn = e.target.closest("[data-pwa-dialog-close]");
    if (pwaCloseBtn) {
      closeIosInstallDialog();
      return;
    }
    if (e.target && e.target.id === "pwa-ios-dialog") {
      var rect = e.target.getBoundingClientRect();
      var clickedOutside =
        e.clientX < rect.left ||
        e.clientX > rect.right ||
        e.clientY < rect.top ||
        e.clientY > rect.bottom;
      if (clickedOutside) {
        closeIosInstallDialog();
        return;
      }
    }

    /* Quests filter pills (All / To Do / Done) */
    var qFilter = e.target.closest("[data-quest-filter]");
    if (qFilter) {
      var mode = qFilter.getAttribute("data-quest-filter");
      var scope = document.getElementById("quests-scope");
      if (scope && mode) {
        scope.setAttribute("data-filter", mode);
        var btns = document.querySelectorAll("[data-quest-filter]");
        for (var j = 0; j < btns.length; j++) {
          var isOn = btns[j].getAttribute("data-quest-filter") === mode;
          btns[j].classList.toggle("is-selected", isOn);
          btns[j].setAttribute("aria-pressed", String(isOn));
        }
      }
      return;
    }

    /* Dismiss live Wrapped homepage banner (keyed per edition ID) */
    var wrDismiss = e.target.closest("[data-wrapped-dismiss]");
    if (wrDismiss) {
      var edId = wrDismiss.getAttribute("data-wrapped-dismiss");
      if (edId) {
        try {
          window.localStorage.setItem("ft_wrapped_dismissed_" + edId, "1");
        } catch (_err) {
          /* ignore storage errors */
        }
      }
      var wrBanner = wrDismiss.closest(".wrapped-banner");
      if (wrBanner) wrBanner.hidden = true;
      return;
    }

    /* Admin Wrapped period preset buttons */
    var wrPreset = e.target.closest("[data-wrapped-preset-start]");
    if (wrPreset) {
      var pStart = wrPreset.getAttribute("data-wrapped-preset-start") || "";
      var pEnd = wrPreset.getAttribute("data-wrapped-preset-end") || "";
      var pTitle = wrPreset.getAttribute("data-wrapped-preset-title") || "";
      var startInput = document.getElementById("wr_start");
      var endInput = document.getElementById("wr_end");
      var titleInput = document.getElementById("wr_title");
      if (startInput && pStart) startInput.value = pStart;
      if (endInput && pEnd) endInput.value = pEnd;
      if (titleInput && pTitle) titleInput.value = pTitle;
      return;
    }
  });

  function getLogSubmitBtn() {
    return document.getElementById("log-submit-btn");
  }

  function clearLogError() {
    if (logErrorTimer) {
      clearTimeout(logErrorTimer);
      logErrorTimer = null;
    }
    var btn = getLogSubmitBtn();
    if (btn) {
      btn.classList.remove("is-error");
    }
  }

  function clearLogCooldown() {
    if (logCooldownTimer) {
      clearTimeout(logCooldownTimer);
      logCooldownTimer = null;
    }
    logCooldownActive = false;
    var btn = getLogSubmitBtn();
    if (btn) {
      btn.classList.remove("is-logged");
      if (!logInFlight && !btn.hasAttribute("data-disabled-by-htmx")) {
        btn.disabled = false;
        btn.removeAttribute("aria-disabled");
      }
    }
  }

  function setLogBusy(busy) {
    logInFlight = busy;
    var btn = getLogSubmitBtn();
    if (!btn) return;
    if (busy) {
      clearLogError();
      clearLogCooldown();
      btn.classList.add("is-logging");
      btn.setAttribute("aria-busy", "true");
      btn.disabled = true;
    } else {
      btn.classList.remove("is-logging");
      btn.removeAttribute("aria-busy");
      if (logCooldownActive) {
        btn.disabled = true;
        btn.setAttribute("aria-disabled", "true");
      } else {
        btn.disabled = false;
        btn.removeAttribute("aria-disabled");
      }
    }
  }

  function showLogConfirmed(label) {
    clearLogError();
    if (logCooldownTimer) {
      clearTimeout(logCooldownTimer);
      logCooldownTimer = null;
    }
    logInFlight = false;
    logCooldownActive = true;
    var btn = getLogSubmitBtn();
    if (!btn) return;
    var doneLabel = btn.querySelector("[data-log-done-label]");
    if (doneLabel) {
      doneLabel.textContent = label || "Logged!";
    }
    btn.classList.remove("is-logging");
    btn.removeAttribute("aria-busy");
    btn.classList.remove("is-logged");
    void btn.offsetWidth;
    btn.classList.add("is-logged");
    btn.disabled = true;
    btn.setAttribute("aria-disabled", "true");
    logCooldownTimer = setTimeout(function () {
      clearLogCooldown();
    }, LOG_COOLDOWN_MS);
  }

  function showLogError(label) {
    clearLogCooldown();
    logInFlight = false;
    var btn = getLogSubmitBtn();
    if (!btn) return;
    var errLabel = btn.querySelector("[data-log-error-label]");
    if (errLabel) {
      errLabel.textContent = label || "Failed — tap to retry";
    }
    btn.classList.remove("is-logging");
    btn.removeAttribute("aria-busy");
    btn.classList.add("is-error");
    btn.disabled = false;
    btn.removeAttribute("aria-disabled");
    if (logErrorTimer) clearTimeout(logErrorTimer);
    logErrorTimer = setTimeout(function () {
      clearLogError();
    }, LOG_ERROR_MS);
  }

  function isLogSetRequest(e) {
    return Boolean(e && e.detail && e.detail.elt && e.detail.elt.id === "log-set-form");
  }

  document.addEventListener(
    "submit",
    function (e) {
      if (e.target && e.target.id === "log-set-form" && (logInFlight || logCooldownActive)) {
        e.preventDefault();
        e.stopPropagation();
      }
    },
    true
  );

  document.addEventListener("htmx:beforeRequest", function (e) {
    if (!isLogSetRequest(e)) return;
    if (logInFlight || logCooldownActive) {
      e.preventDefault();
      return;
    }
    setLogBusy(true);
  });

  document.addEventListener("htmx:afterRequest", function (e) {
    if (!isLogSetRequest(e)) return;
    setLogBusy(false);
  });

  document.addEventListener("htmx:sendError", function (e) {
    if (!isLogSetRequest(e)) return;
    showLogError("Offline — tap to retry");
  });

  document.addEventListener("htmx:responseError", function (e) {
    if (!isLogSetRequest(e)) return;
    showLogError("Failed — tap to retry");
  });

  function berlinTodayYmd() {
    try {
      return new Intl.DateTimeFormat("en-CA", {
        timeZone: "Europe/Berlin",
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
      }).format(new Date());
    } catch (_err) {
      var now = new Date();
      return (
        now.getFullYear() +
        "-" +
        String(now.getMonth() + 1).padStart(2, "0") +
        "-" +
        String(now.getDate()).padStart(2, "0")
      );
    }
  }

  function formatRestElapsed(elapsedSec) {
    var sec = Math.max(0, Math.floor(elapsedSec));
    if (sec < 60) return sec + "s";
    if (sec < 3600) {
      var mins = Math.floor(sec / 60);
      var rem = sec % 60;
      return mins + ":" + String(rem).padStart(2, "0");
    }
    var hours = Math.floor(sec / 3600);
    var remMins = Math.floor((sec % 3600) / 60);
    return hours + "h " + String(remMins).padStart(2, "0") + "m";
  }

  function readRestState() {
    try {
      var raw = window.localStorage.getItem(REST_TIMER_KEY);
      if (!raw) return null;
      var parsed = JSON.parse(raw);
      if (
        !parsed ||
        typeof parsed.tsMs !== "number" ||
        !isFinite(parsed.tsMs) ||
        typeof parsed.date !== "string"
      ) {
        return null;
      }
      return parsed;
    } catch (_err) {
      return null;
    }
  }

  function writeRestState(state) {
    try {
      window.localStorage.setItem(REST_TIMER_KEY, JSON.stringify(state));
    } catch (_err) {
      /* ignore storage errors */
    }
  }

  function clearRestTimer() {
    if (restTickTimer) {
      clearTimeout(restTickTimer);
      restTickTimer = null;
    }
    try {
      window.localStorage.removeItem(REST_TIMER_KEY);
    } catch (_err) {
      /* ignore storage errors */
    }
    var el = document.getElementById("rest-timer");
    if (el) {
      el.textContent = "";
      el.hidden = true;
    }
  }

  function tickRestTimer() {
    if (restTickTimer) {
      clearTimeout(restTickTimer);
      restTickTimer = null;
    }
    var el = document.getElementById("rest-timer");
    var state = readRestState();
    var syncEl = document.getElementById("rest-timer-sync");
    var domAthleteId = syncEl ? syncEl.getAttribute("data-rest-athlete-id") || "" : "";
    if (!state || (domAthleteId && state.athleteId !== domAthleteId)) {
      if (el) {
        el.textContent = "";
        el.hidden = true;
      }
      return;
    }
    if (berlinTodayYmd() !== state.date) {
      clearRestTimer();
      return;
    }
    var elapsedSec = Math.max(0, Math.floor((Date.now() - state.tsMs) / 1000));
    if (el) {
      el.textContent = formatRestElapsed(elapsedSec);
      el.hidden = false;
    }
    var delayMs = elapsedSec < 3600 ? 1000 : Math.max(1000, (60 - (elapsedSec % 60)) * 1000);
    restTickTimer = setTimeout(tickRestTimer, delayMs);
  }

  function syncRestTimerFromDom() {
    var syncEl = document.getElementById("rest-timer-sync");
    if (!syncEl) {
      tickRestTimer();
      return;
    }
    var today = syncEl.getAttribute("data-today-berlin") || berlinTodayYmd();
    if (berlinTodayYmd() !== today) {
      clearRestTimer();
      return;
    }
    var athleteId = syncEl.getAttribute("data-rest-athlete-id") || "";
    if (syncEl.getAttribute("data-is-today") !== "1") {
      var existing = readRestState();
      if (!athleteId || !existing || existing.athleteId !== athleteId) {
        if (restTickTimer) {
          clearTimeout(restTickTimer);
          restTickTimer = null;
        }
        var timerEl = document.getElementById("rest-timer");
        if (timerEl) {
          timerEl.textContent = "";
          timerEl.hidden = true;
        }
        return;
      }
      tickRestTimer();
      return;
    }
    var lastSetAt = syncEl.getAttribute("data-last-set-at") || "";
    if (!athleteId || !lastSetAt) {
      clearRestTimer();
      return;
    }
    var tsMs = Date.parse(lastSetAt);
    if (!isFinite(tsMs)) {
      clearRestTimer();
      return;
    }
    writeRestState({ athleteId: athleteId, date: today, tsMs: tsMs });
    tickRestTimer();
  }

  document.addEventListener("ft:setLogged", function (e) {
    var detail = e && e.detail ? e.detail : {};
    var label = detail.label ? detail.label : "Logged!";
    showLogConfirmed(label);
    if (detail.isTodayOwnSet && detail.loggedAt) {
      var tsMs = Date.parse(detail.loggedAt);
      if (isFinite(tsMs)) {
        var syncEl = document.getElementById("rest-timer-sync");
        var athleteId = syncEl ? syncEl.getAttribute("data-rest-athlete-id") || "" : "";
        writeRestState({ athleteId: athleteId, date: berlinTodayYmd(), tsMs: tsMs });
        tickRestTimer();
      }
    }
  });

  document.addEventListener("ft:setUndone", function () {
    clearLogCooldown();
    clearLogError();
  });

  document.addEventListener("change", function (e) {
    if (e.target && e.target.closest && e.target.closest("#log-set-form")) {
      clearLogCooldown();
      clearLogError();
    }
    if (e.target && e.target.id === "exercise") {
      syncExerciseUI(e.target.value);
    }
    if (e.target && e.target.id === "bodyweight_kg") {
      var rawBw = String(e.target.value || "").trim();
      var parsedBw = parseNumInput(rawBw);
      if (rawBw === "" || (!isNaN(parsedBw) && parsedBw > 0 && parsedBw <= 1000)) {
        saveLoadPrefs({ load_mode: currentLoadMode(), bodyweight_kg: rawBw });
      }
    }
    if (e.target && e.target.hasAttribute("data-emom-filter")) {
      applyEmomRecordFilters(false);
    }
    if (e.target && e.target.closest && e.target.closest("#logs-filter-form")) {
      syncLogsClearButton();
    }
    if (e.target && e.target.hasAttribute("data-autosubmit")) {
      var form = e.target.closest("form");
      if (form) form.submit();
    }
  });

  document.addEventListener("input", function (e) {
    if (!e.target) return;
    if (e.target.closest && e.target.closest("#log-set-form")) {
      clearLogCooldown();
      clearLogError();
    }
    if (e.target.id === "sets") syncSetPills(e.target.value);
    if (e.target.id === "added_load_pct") syncLoadUI("pct");
    if (e.target.id === "added_load_kg" || e.target.id === "bodyweight_kg") {
      syncLoadUI("kg");
    }
    if (e.target.closest && e.target.closest("#logs-filter-form")) {
      syncLogsClearButton();
    }
    if (e.target.id === "reps") syncRepPresets(e.target.value);
  });

  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape") {
      var openMenus = document.querySelectorAll("details.nav-more[open]");
      for (var i = 0; i < openMenus.length; i++) {
        openMenus[i].removeAttribute("open");
      }
    }
  });

  function syncAppBadge() {
    if (
      !navigator ||
      typeof navigator.setAppBadge !== "function" ||
      typeof navigator.clearAppBadge !== "function"
    ) {
      return;
    }
    var el = document.getElementById("global-daily-status");
    if (!el) return;
    var renderedDate = el.getAttribute("data-today-berlin");
    if (renderedDate && renderedDate !== berlinTodayYmd()) return;
    var state = el.getAttribute("data-goal-met");
    if (state === "0") {
      navigator.setAppBadge(1).catch(function () {
        /* ignore unsupported or permission errors */
      });
    } else if (state === "1") {
      navigator.clearAppBadge().catch(function () {
        /* ignore unsupported or permission errors */
      });
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    var wrBanners = document.querySelectorAll("[data-wrapped-banner-id]");
    for (var w = 0; w < wrBanners.length; w++) {
      var b = wrBanners[w];
      if (b.getAttribute("data-wrapped-test") === "1") continue;
      var id = b.getAttribute("data-wrapped-banner-id");
      if (!id) continue;
      try {
        if (window.localStorage.getItem("ft_wrapped_dismissed_" + id) === "1") {
          b.hidden = true;
        }
      } catch (_err) {
        /* ignore */
      }
    }
    syncRestTimerFromDom();
    syncAppBadge();
    applyEmomRecordFilters(false);
    syncLogsClearButton();
  });

  document.addEventListener("visibilitychange", function () {
    if (!document.hidden) {
      tickRestTimer();
      syncAppBadge();
    }
  });

  document.addEventListener("htmx:oobAfterSwap", function (e) {
    if (e && e.detail && e.detail.target && e.detail.target.id === "global-daily-status") {
      syncAppBadge();
    }
  });

  document.addEventListener("htmx:afterSettle", function () {
    syncAppBadge();
  });

  document.addEventListener("htmx:afterSwap", function (e) {
    if (e && e.detail && e.detail.target && e.detail.target.id === "log-set-form-wrap") {
      if (hangRunning) stopHangTimer(false);
      logInFlight = false;
      clearLogCooldown();
      clearLogError();
    }
    var ex = document.getElementById("exercise");
    if (ex) syncExerciseUI(ex.value);
    var reps = document.getElementById("reps");
    if (reps) syncRepPresets(reps.value);
    var sets = document.getElementById("sets");
    if (sets) syncSetPills(sets.value);
    if (document.getElementById("load-tray")) syncLoadUI("init");
    if (
      e &&
      e.detail &&
      e.detail.target &&
      (e.detail.target.id === "dashboard-body" || e.detail.target.id === "log-set-form-wrap")
    ) {
      syncRestTimerFromDom();
    }
    if (
      e &&
      e.detail &&
      ((e.detail.target && e.detail.target.id === "emom-challenge-box") ||
        (e.detail.elt &&
          (e.detail.elt.id === "emom-form" ||
            (e.detail.elt.getAttribute &&
              e.detail.elt.getAttribute("hx-target") === "#emom-challenge-box"))))
    ) {
      applyEmomRecordFilters(true);
    }
  });
})();
