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

  function clampInt(val, input) {
    var minAttr = input.getAttribute("min");
    var maxAttr = input.getAttribute("max");
    var n = Math.round(val);
    if (minAttr !== null && minAttr !== "") {
      var mn = parseInt(minAttr, 10);
      if (!isNaN(mn) && n < mn) n = mn;
    }
    if (maxAttr !== null && maxAttr !== "") {
      var mx = parseInt(maxAttr, 10);
      if (!isNaN(mx) && n > mx) n = mx;
    }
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

  function syncLoadPills(val) {
    var v = String(val);
    var pills = document.querySelectorAll('[data-set-target="#added_load_pct"]');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle("is-selected", pills[i].getAttribute("data-set-value") === v);
    }
    var toggle = document.querySelector("[data-load-toggle]");
    if (toggle) {
      var n = parseInt(v, 10) || 0;
      toggle.classList.toggle("is-active", n > 0);
      var lbl = toggle.querySelector("[data-load-badge]");
      if (lbl) {
        lbl.textContent = n > 0 ? "Load: +" + n + "%" : "+ Load";
      }
    }
  }

  function syncRepPresets(val) {
    var v = String(val);
    var pills = document.querySelectorAll('[data-set-target="#reps"]');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle("is-selected", pills[i].getAttribute("data-set-value") === v);
    }
  }

  function syncExerciseUI(exName) {
    var isHang = exName === "Hang (sec)";
    var pills = document.querySelectorAll("[data-select-exercise]");
    for (var i = 0; i < pills.length; i++) {
      var active = pills[i].getAttribute("data-select-exercise") === exName;
      pills[i].classList.toggle("is-selected", active);
      pills[i].setAttribute("aria-pressed", active ? "true" : "false");
    }

    var repsLabel = document.querySelector("[data-reps-label]");
    if (repsLabel) {
      repsLabel.textContent = isHang ? "Seconds" : "Reps";
    }

    var repStepper = document.querySelector("[data-rep-stepper]");
    if (repStepper) {
      var bigMinus = repStepper.querySelector('[data-step-slot="big-minus"]');
      var smMinus = repStepper.querySelector('[data-step-slot="small-minus"]');
      var smPlus = repStepper.querySelector('[data-step-slot="small-plus"]');
      var bigPlus = repStepper.querySelector('[data-step-slot="big-plus"]');
      if (bigMinus && smMinus && smPlus && bigPlus) {
        if (isHang) {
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
      timerBar.hidden = !isHang;
      if (!isHang && hangRunning) {
        stopHangTimer(false);
      }
    }
  }

  function applyStep(btn) {
    var sel = btn.getAttribute("data-step-target");
    var delta = parseInt(btn.getAttribute("data-step") || "0", 10);
    if (!sel || !delta) return;
    var input = document.querySelector(sel);
    if (!input) return;
    var cur = parseInt(input.value, 10);
    if (isNaN(cur)) cur = 0;
    var next = clampInt(cur + delta, input);
    if (String(next) !== String(input.value)) {
      input.value = String(next);
      if (sel === "#sets") syncSetPills(next);
      if (sel === "#added_load_pct") syncLoadPills(next);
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

  document.addEventListener("click", function (e) {
    /* Close nav-more popover when clicking outside */
    var openMenus = document.querySelectorAll("details.nav-more[open]");
    for (var i = 0; i < openMenus.length; i++) {
      if (!openMenus[i].contains(e.target)) {
        openMenus[i].removeAttribute("open");
      }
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
        var next = clampInt(parseInt(val, 10) || 0, input);
        input.value = String(next);
        if (sel === "#sets") syncSetPills(next);
        if (sel === "#added_load_pct") syncLoadPills(next);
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
  });

  document.addEventListener("change", function (e) {
    if (e.target && e.target.id === "exercise") {
      syncExerciseUI(e.target.value);
    }
    if (e.target && e.target.hasAttribute("data-autosubmit")) {
      var form = e.target.closest("form");
      if (form) form.submit();
    }
  });

  document.addEventListener("input", function (e) {
    if (!e.target) return;
    if (e.target.id === "sets") syncSetPills(e.target.value);
    if (e.target.id === "added_load_pct") syncLoadPills(e.target.value);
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

  document.addEventListener("htmx:afterSwap", function (e) {
    var ex = document.getElementById("exercise");
    if (ex) syncExerciseUI(ex.value);
    var reps = document.getElementById("reps");
    if (reps) syncRepPresets(reps.value);
    var sets = document.getElementById("sets");
    if (sets) syncSetPills(sets.value);
    var load = document.getElementById("added_load_pct");
    if (load) syncLoadPills(load.value);
  });
})();
