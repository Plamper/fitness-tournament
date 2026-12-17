/* Interactive Spotify Wrapped-style story deck & offline PNG share card generator. */
(function () {
  "use strict";

  var SLIDE_DURATION_MS = 7500;
  var deck = document.getElementById("wr-deck");
  var slidesWrap = document.getElementById("wr-slides");
  var progressWrap = document.getElementById("wr-progress");
  var prevBtn = document.getElementById("wr-prev-btn");
  var nextBtn = document.getElementById("wr-next-btn");
  var pauseBtn = document.getElementById("wr-pause-btn");
  var counterEl = document.getElementById("wr-counter");
  var replayBtn = document.getElementById("wr-replay-btn");
  var copyBtn = document.getElementById("wr-copy-text");
  var copyLinkBtn = document.getElementById("wr-copy-link");
  var pngBtn = document.getElementById("wr-download-png");
  var statusEl = document.getElementById("wr-share-status");

  if (!deck || !slidesWrap || !progressWrap) return;

  var slides = Array.prototype.slice.call(slidesWrap.querySelectorAll("[data-slide]"));
  if (!slides.length) return;

  var reducedMotion =
    window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var current = 0;
  var paused = reducedMotion;
  var timerId = null;
  var touchStartX = null;
  var touchStartY = null;

  deck.style.setProperty("--wr-dur", SLIDE_DURATION_MS + "ms");
  if (reducedMotion) {
    deck.classList.add("is-manual");
  }

  // Build progress segments dynamically based on rendered slides
  var segments = [];
  for (var i = 0; i < slides.length; i++) {
    var seg = document.createElement("button");
    seg.type = "button";
    seg.className = "wr-seg";
    seg.setAttribute("role", "tab");
    seg.setAttribute("aria-label", "Go to slide " + (i + 1));
    var fill = document.createElement("span");
    fill.className = "wr-seg-fill";
    seg.appendChild(fill);
    (function (idx) {
      seg.addEventListener("click", function (ev) {
        ev.stopPropagation();
        goTo(idx);
      });
    })(i);
    progressWrap.appendChild(seg);
    segments.push(seg);
  }

  function clearTimer() {
    if (timerId !== null) {
      window.clearTimeout(timerId);
      timerId = null;
    }
  }

  function scheduleNext() {
    clearTimer();
    if (paused || reducedMotion || current >= slides.length - 1) return;
    timerId = window.setTimeout(function () {
      goTo(current + 1);
    }, SLIDE_DURATION_MS);
  }

  function animateCountUps(slideEl) {
    if (reducedMotion) return;
    var els = slideEl.querySelectorAll("[data-countup]");
    for (var j = 0; j < els.length; j++) {
      (function (el) {
        var target = parseInt(el.getAttribute("data-countup"), 10);
        if (!isFinite(target) || target <= 0) return;
        var duration = 700;
        var start = performance.now();
        function frame(now) {
          var t = Math.min(1, (now - start) / duration);
          var eased = 1 - Math.pow(1 - t, 3);
          el.textContent = String(Math.round(target * eased));
          if (t < 1) {
            window.requestAnimationFrame(frame);
          } else {
            el.textContent = String(target);
          }
        }
        el.textContent = "0";
        window.requestAnimationFrame(frame);
      })(els[j]);
    }
  }

  function updatePauseUI() {
    deck.classList.toggle("is-paused", paused);
    if (pauseBtn) {
      pauseBtn.setAttribute("aria-label", paused ? "Resume auto-advance" : "Pause auto-advance");
      var lbl = pauseBtn.querySelector("[data-pause-label]");
      if (lbl) lbl.textContent = paused ? "▶" : "❚❚";
    }
  }

  function goTo(index) {
    if (index < 0) index = 0;
    if (index >= slides.length) index = slides.length - 1;
    current = index;

    for (var k = 0; k < slides.length; k++) {
      var active = k === current;
      slides[k].classList.toggle("is-active", active);
      slides[k].setAttribute("aria-hidden", active ? "false" : "true");
      if (active) {
        slides[k].scrollTop = 0;
      }

      var seg = segments[k];
      seg.classList.remove("is-active", "is-done");
      // Force reflow so active progress animation restarts cleanly
      void seg.offsetWidth;
      if (k < current) {
        seg.classList.add("is-done");
      } else if (k === current) {
        seg.classList.add("is-active");
      }
      seg.setAttribute("aria-selected", active ? "true" : "false");
    }

    if (counterEl) {
      counterEl.textContent = current + 1 + " / " + slides.length;
    }
    if (prevBtn) prevBtn.disabled = current === 0;
    if (nextBtn) nextBtn.disabled = current === slides.length - 1;

    animateCountUps(slides[current]);
    scheduleNext();
  }

  function isInteractiveTarget(target) {
    return !!(
      target &&
      target.closest &&
      target.closest("a, button, select, input, textarea, label, .wr-poster")
    );
  }

  slidesWrap.addEventListener("click", function (ev) {
    if (isInteractiveTarget(ev.target)) return;
    var rect = slidesWrap.getBoundingClientRect();
    var relX = (ev.clientX - rect.left) / Math.max(1, rect.width);
    if (relX < 0.32) {
      goTo(current - 1);
    } else {
      goTo(current + 1);
    }
  });

  slidesWrap.addEventListener(
    "touchstart",
    function (ev) {
      if (!ev.touches || ev.touches.length !== 1) return;
      touchStartX = ev.touches[0].clientX;
      touchStartY = ev.touches[0].clientY;
    },
    { passive: true }
  );

  slidesWrap.addEventListener(
    "touchend",
    function (ev) {
      if (touchStartX === null || !ev.changedTouches || !ev.changedTouches.length) return;
      var dx = ev.changedTouches[0].clientX - touchStartX;
      var dy = ev.changedTouches[0].clientY - touchStartY;
      touchStartX = null;
      touchStartY = null;
      if (Math.abs(dx) > 45 && Math.abs(dx) > Math.abs(dy) * 1.2) {
        if (dx < 0) goTo(current + 1);
        else goTo(current - 1);
      }
    },
    { passive: true }
  );

  document.addEventListener("keydown", function (ev) {
    if (ev.target && /INPUT|SELECT|TEXTAREA/.test(ev.target.tagName)) return;
    if (ev.key === "ArrowRight" || ev.key === " ") {
      ev.preventDefault();
      goTo(current + 1);
    } else if (ev.key === "ArrowLeft") {
      ev.preventDefault();
      goTo(current - 1);
    } else if (ev.key === "Escape") {
      window.location.href = "/";
    }
  });

  if (prevBtn) {
    prevBtn.addEventListener("click", function () {
      goTo(current - 1);
    });
  }
  if (nextBtn) {
    nextBtn.addEventListener("click", function () {
      goTo(current + 1);
    });
  }
  if (pauseBtn) {
    pauseBtn.addEventListener("click", function () {
      paused = !paused;
      deck.classList.toggle("is-manual", paused);
      updatePauseUI();
      if (paused) clearTimer();
      else scheduleNext();
    });
  }
  if (replayBtn) {
    replayBtn.addEventListener("click", function () {
      goTo(0);
    });
  }

  var inlineNextBtns = document.querySelectorAll("[data-wr-next]");
  for (var b = 0; b < inlineNextBtns.length; b++) {
    inlineNextBtns[b].addEventListener("click", function () {
      goTo(current + 1);
    });
  }

  // ── Share Card Helpers (Text Copy & Client-Side Canvas PNG) ─────────
  function readShareData() {
    var scriptEl = document.getElementById("wrapped-share-data");
    if (!scriptEl) return null;
    try {
      return JSON.parse(scriptEl.textContent || "{}");
    } catch (_err) {
      return null;
    }
  }

  function showStatus(msg) {
    if (!statusEl) return;
    statusEl.textContent = msg;
    window.setTimeout(function () {
      if (statusEl.textContent === msg) statusEl.textContent = "";
    }, 3200);
  }

  function copyPlainText(text, okMsg) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(
        function () {
          showStatus(okMsg);
        },
        function () {
          showStatus("Could not access clipboard.");
        }
      );
    } else {
      var ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      try {
        document.execCommand("copy");
        showStatus(okMsg);
      } catch (_err) {
        showStatus("Could not copy text.");
      }
      document.body.removeChild(ta);
    }
  }

  if (copyLinkBtn) {
    copyLinkBtn.addEventListener("click", function () {
      var url = copyLinkBtn.getAttribute("data-share-url");
      if (!url) return;
      copyPlainText(url, "Member-only share link copied!");
    });
  }

  if (copyBtn) {
    copyBtn.addEventListener("click", function () {
      var d = readShareData();
      if (!d) return;
      var lines = [
        d.title + " (" + d.period + ") — " + d.athlete,
        "Archetype: " + d.archetype_title + " [" + d.archetype_badge + "]",
        "Points: " + d.total_points + " (#" + d.rank + ") · Goals: " + d.goals_met + " · Best Streak: " + d.best_streak + "d · Wins: " + d.wins,
      ];
      if (d.top_exercises && d.top_exercises.length) {
        lines.push("Top Exercises:");
        for (var i = 0; i < d.top_exercises.length; i++) {
          var ex = d.top_exercises[i];
          var repsTxt = ex.reps ? " — " + ex.reps : "";
          lines.push("  " + (i + 1) + ". " + ex.name + repsTxt + " (" + ex.points + " pts)");
        }
      }
      if (d.favorite_quest) {
        var qCnt = d.favorite_quest_count > 0 ? " (" + d.favorite_quest_count + "x)" : "";
        lines.push("Top Quest: " + d.favorite_quest + qCnt);
      }
      lines.push(d.site_label || "fitness.plamper.org");
      copyPlainText(lines.join("\n"), "Recap copied to clipboard!");
    });
  }

  function drawRoundedRect(ctx, x, y, w, h, r) {
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.lineTo(x + w - r, y);
    ctx.quadraticCurveTo(x + w, y, x + w, y + r);
    ctx.lineTo(x + w, y + h - r);
    ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    ctx.lineTo(x + r, y + h);
    ctx.quadraticCurveTo(x, y + h, x, y + h - r);
    ctx.lineTo(x, y + r);
    ctx.quadraticCurveTo(x, y, x + r, y);
    ctx.closePath();
  }

  if (pngBtn) {
    pngBtn.addEventListener("click", function () {
      var d = readShareData();
      if (!d) return;
      var W = 1080;
      var H = 1350;
      var canvas = document.createElement("canvas");
      canvas.width = W;
      canvas.height = H;
      var ctx = canvas.getContext("2d");
      if (!ctx) return;

      // Kanagawa Dragon background + soft radial glows
      ctx.fillStyle = "#0d0c0c";
      ctx.fillRect(0, 0, W, H);

      var g1 = ctx.createRadialGradient(W * 0.85, H * 0.12, 20, W * 0.85, H * 0.12, 620);
      g1.addColorStop(0, "rgba(230, 195, 132, 0.24)");
      g1.addColorStop(1, "rgba(13, 12, 12, 0)");
      ctx.fillStyle = g1;
      ctx.fillRect(0, 0, W, H);

      var g2 = ctx.createRadialGradient(W * 0.15, H * 0.88, 20, W * 0.15, H * 0.88, 620);
      g2.addColorStop(0, "rgba(135, 169, 135, 0.18)");
      g2.addColorStop(1, "rgba(13, 12, 12, 0)");
      ctx.fillStyle = g2;
      ctx.fillRect(0, 0, W, H);

      // Outer border card
      drawRoundedRect(ctx, 56, 56, W - 112, H - 112, 16);
      ctx.fillStyle = "rgba(24, 22, 22, 0.88)";
      ctx.fill();
      ctx.lineWidth = 3;
      ctx.strokeStyle = "rgba(196, 178, 138, 0.45)";
      ctx.stroke();

      // Header
      ctx.fillStyle = "#e6c384";
      ctx.font = "700 28px Inconsolata, monospace";
      ctx.fillText((d.title || "WRAPPED").toUpperCase(), 108, 128);
      ctx.fillStyle = "#a6a69c";
      ctx.font = "400 25px Inconsolata, monospace";
      ctx.textAlign = "right";
      ctx.fillText(d.period || "", W - 108, 128);
      ctx.textAlign = "left";

      // Athlete Name & Archetype
      ctx.fillStyle = "#dcd7ba";
      ctx.font = "700 72px Alegreya, Georgia, serif";
      ctx.fillText(d.athlete || "", 108, 224);

      ctx.fillStyle = "#c4b28a";
      ctx.font = "600 34px 'Alegreya Sans', sans-serif";
      ctx.fillText(d.archetype_title || "", 108, 278);
      ctx.fillStyle = "#87a987";
      ctx.font = "700 22px Inconsolata, monospace";
      ctx.fillText(d.archetype_badge || "", 108, 314);

      // 4-Stat Strip
      var stats = [
        { val: d.total_points, lbl: "POINTS" },
        { val: String(d.goals_met), lbl: "GOALS MET" },
        { val: d.best_streak + "d", lbl: "BEST STREAK" },
        { val: String(d.wins), lbl: "21:30 WINS" },
      ];
      var boxW = (W - 216 - 54) / 4;
      for (var s = 0; s < stats.length; s++) {
        var bx = 108 + s * (boxW + 18);
        drawRoundedRect(ctx, bx, 354, boxW, 142, 10);
        ctx.fillStyle = "#121010";
        ctx.fill();
        ctx.lineWidth = 2;
        ctx.strokeStyle = "#282727";
        ctx.stroke();

        ctx.fillStyle = s === 0 ? "#87a987" : "#dcd7ba";
        ctx.font = "700 42px Inconsolata, monospace";
        ctx.textAlign = "center";
        ctx.fillText(stats[s].val, bx + boxW / 2, 424);
        ctx.fillStyle = "#a6a69c";
        ctx.font = "400 19px Inconsolata, monospace";
        ctx.fillText(stats[s].lbl, bx + boxW / 2, 468);
      }
      ctx.textAlign = "left";

      // Top Exercises (with reps + points)
      ctx.fillStyle = "#a6a69c";
      ctx.font = "700 22px Inconsolata, monospace";
      ctx.fillText("TOP EXERCISES", 108, 548);

      var exList = d.top_exercises || [];
      if (!exList.length) {
        ctx.fillStyle = "#a6a69c";
        ctx.font = "400 30px 'Alegreya Sans', sans-serif";
        ctx.fillText("Ready for set #1 next season.", 108, 614);
      } else {
        for (var e = 0; e < Math.min(5, exList.length); e++) {
          var ey = 574 + e * 88;
          drawRoundedRect(ctx, 108, ey, W - 216, 76, 10);
          ctx.fillStyle = "#141212";
          ctx.fill();
          ctx.strokeStyle = "#282727";
          ctx.stroke();

          ctx.fillStyle = "#c4b28a";
          ctx.font = "700 26px Inconsolata, monospace";
          ctx.fillText("#" + (e + 1), 134, ey + 48);

          ctx.fillStyle = "#dcd7ba";
          ctx.font = "600 28px 'Alegreya Sans', sans-serif";
          ctx.fillText(exList[e].name, 190, ey + 48);

          ctx.textAlign = "right";
          ctx.fillStyle = "#e6c384";
          ctx.font = "700 25px Inconsolata, monospace";
          ctx.fillText(exList[e].points + " pts", W - 134, ey + 33);

          ctx.fillStyle = "#87a987";
          ctx.font = "500 20px Inconsolata, monospace";
          var volLine = exList[e].volume || exList[e].reps || "";
          ctx.fillText(volLine, W - 134, ey + 60);
          ctx.textAlign = "left";
        }
      }

      // Top Quest spotlight box
      if (d.favorite_quest) {
        var qy = 1032;
        drawRoundedRect(ctx, 108, qy, W - 216, 108, 10);
        ctx.fillStyle = "rgba(135, 169, 135, 0.08)";
        ctx.fill();
        ctx.lineWidth = 2;
        ctx.strokeStyle = "rgba(135, 169, 135, 0.38)";
        ctx.stroke();

        ctx.fillStyle = "#a6a69c";
        ctx.font = "700 20px Inconsolata, monospace";
        ctx.fillText("TOP QUEST", 136, qy + 36);

        ctx.fillStyle = "#dcd7ba";
        ctx.font = "600 30px 'Alegreya Sans', sans-serif";
        ctx.fillText(d.favorite_quest, 136, qy + 80);

        if (d.favorite_quest_count > 0) {
          ctx.textAlign = "right";
          ctx.fillStyle = "#87a987";
          ctx.font = "700 36px Inconsolata, monospace";
          ctx.fillText(d.favorite_quest_count + "×", W - 136, qy + 56);
          ctx.fillStyle = "#a6a69c";
          ctx.font = "400 18px Inconsolata, monospace";
          ctx.fillText("COMPLETED", W - 136, qy + 86);
          ctx.textAlign = "left";
        }
      }

      // Footer
      ctx.strokeStyle = "#282727";
      ctx.beginPath();
      ctx.moveTo(108, H - 154);
      ctx.lineTo(W - 108, H - 154);
      ctx.stroke();

      ctx.fillStyle = "#a6a69c";
      ctx.font = "400 26px Inconsolata, monospace";
      ctx.fillText("FITNESS TOURNAMENT", 108, H - 104);
      ctx.textAlign = "right";
      ctx.fillStyle = "#c4b28a";
      ctx.fillText(d.site_label || "fitness.plamper.org", W - 108, H - 104);

      var link = document.createElement("a");
      var safeName = (d.athlete || "wrapped").toLowerCase().replace(/[^a-z0-9]+/g, "-");
      link.download = safeName + "-wrapped.png";
      link.href = canvas.toDataURL("image/png");
      link.click();
      showStatus("Saved PNG keepsake card!");
    });
  }

  updatePauseUI();
  goTo(0);
})();
