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
