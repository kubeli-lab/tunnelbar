// TunnelBar site. Shared by the English and French pages; every text this script writes
// comes from the TEXT table below, chosen by the page's lang attribute.
(() => {
  "use strict";

  const LANG = document.documentElement.lang === "fr" ? "fr" : "en";
  const TEXT = {
    en: {
      copy: "Copy", copied: "Copied", copyFailed: "Press Cmd+C",
      anchor: "Link to this section", toc: "On this page",
      filterLabel: "Filter the problems", filterPlaceholder: "Type a word of the message…",
      filterCount: (n, total) => `${n} of ${total} shown`,
      permsHead: "Done", permsRow: (name) => `Permission ${name} is set`,
      permsProgress: (n, total) => `${n} of ${total} permissions set`,
      permsAll: "All set. Create the token.",
      table: "Table",
      panelTitle: "TunnelBar", panelRunning: (n) => (n === 1 ? "1 tunnel running" : `${n} tunnels running`),
      panelHint: "Try it: flip a switch. This is a demo.",
      demoLabel: "Demo of the menu bar panel",
      toggle: (name) => `Run ${name}`,
      stopped: "Stopped", running: "Running", runningQuick: "Running · open to anyone with the address",
      runningPublic: "Running · public on purpose",
      runningForward: "Connected to postgres-0 · 127.0.0.1:5432",
      idleNote: (m) => `stops after ${m} min without traffic`,
      refused: "Not started: nothing protects this address.",
      protectIt: "Protect it", makePublic: "Make it public",
      protectedNow: "Protected: only you@example.com gets in.",
      idleStopped: "Stopped: no traffic for 30 minutes.",
      idleStoppedForward: "Stopped: no connection for 30 minutes.",
      wait: "Let 30 minutes pass with no traffic", reset: "Reset the demo",
      kindQuick: "quick", kindDomain: "domain", kindForward: "local only", noProtection: "no protection",
      flowLabel: "Demo of a visit to a protected tunnel",
      flowProtection: "Access protection", flowOn: "On", flowOff: "Off (public on purpose)",
      flowVisitor: "Visitor", flowAllowed: "alice@example.com (allowed)", flowDenied: "mallory@example.com (not allowed)",
      flowSend: "Send a visit",
      nodes: ["Visitor", "Cloudflare", "Tunnel", "Your service"],
      nodeSub: ["a browser", "Access", "cloudflared", "localhost:3000"],
      stepOpen: (who) => `${who} opens https://app.example.com`,
      stepAsk: "Cloudflare Access asks who they are and emails a one-time code.",
      stepOk: "The address is on the allow list, so Access lets the visit through.",
      stepDenied: (who) => `${who} is not on the allow list. The visit stops at Cloudflare.`,
      stepNever: "Your Mac never saw the request.",
      stepPublic: "No sign-in is asked: this tunnel is public on purpose.",
      stepTunnel: "The request goes down the tunnel. Your Mac only makes an outbound connection, so no port is open.",
      stepAnswer: "Your service answers, and the page comes back the same way.",
      stepWarn: "Anyone on the internet can do the same.",
      ids: { perms: "create-the-api-token", trouble: "troubleshooting" },
    },
    fr: {
      copy: "Copier", copied: "Copié", copyFailed: "Appuyez sur Cmd+C",
      anchor: "Lien vers cette section", toc: "Dans cette page",
      filterLabel: "Filtrer les problèmes", filterPlaceholder: "Tapez un mot du message…",
      filterCount: (n, total) => `${n} sur ${total} affichés`,
      permsHead: "Fait", permsRow: (name) => `La permission ${name} est réglée`,
      permsProgress: (n, total) => `${n} permissions sur ${total} réglées`,
      permsAll: "Tout est réglé. Créez le jeton.",
      table: "Tableau",
      panelTitle: "TunnelBar", panelRunning: (n) => (n === 1 ? "1 tunnel en cours" : `${n} tunnels en cours`),
      panelHint: "Essayez : basculez un interrupteur. C'est une démo.",
      demoLabel: "Démo du panneau de la barre de menus",
      toggle: (name) => `Lancer ${name}`,
      stopped: "Arrêté", running: "En cours", runningQuick: "En cours · ouvert à toute personne qui a l'adresse",
      runningPublic: "En cours · public volontairement",
      runningForward: "Connecté à postgres-0 · 127.0.0.1:5432",
      idleNote: (m) => `s'arrête après ${m} min sans trafic`,
      refused: "Non démarré : rien ne protège cette adresse.",
      protectIt: "La protéger", makePublic: "La rendre publique",
      protectedNow: "Protégée : seul vous@example.com entre.",
      idleStopped: "Arrêté : aucun trafic depuis 30 minutes.",
      idleStoppedForward: "Arrêté : aucune connexion depuis 30 minutes.",
      wait: "Laisser passer 30 minutes sans trafic", reset: "Réinitialiser la démo",
      kindQuick: "rapide", kindDomain: "domaine", kindForward: "local uniquement", noProtection: "sans protection",
      flowLabel: "Démo d'une visite sur un tunnel protégé",
      flowProtection: "Protection Access", flowOn: "Activée", flowOff: "Désactivée (public volontairement)",
      flowVisitor: "Visiteur", flowAllowed: "alice@example.com (autorisée)", flowDenied: "mallory@example.com (non autorisée)",
      flowSend: "Envoyer une visite",
      nodes: ["Visiteur", "Cloudflare", "Tunnel", "Votre service"],
      nodeSub: ["un navigateur", "Access", "cloudflared", "localhost:3000"],
      stepOpen: (who) => `${who} ouvre https://app.example.com`,
      stepAsk: "Cloudflare Access demande qui est la personne et lui envoie un code à usage unique par e-mail.",
      stepOk: "L'adresse est sur la liste autorisée : Access laisse passer la visite.",
      stepDenied: (who) => `${who} n'est pas sur la liste autorisée. La visite s'arrête chez Cloudflare.`,
      stepNever: "Votre Mac n'a jamais vu la requête.",
      stepPublic: "Aucune connexion demandée : ce tunnel est public volontairement.",
      stepTunnel: "La requête descend dans le tunnel. Votre Mac ouvre seulement une connexion sortante : aucun port n'est ouvert.",
      stepAnswer: "Votre service répond et la page revient par le même chemin.",
      stepWarn: "N'importe qui sur Internet peut faire de même.",
      ids: { perms: "créer-le-jeton-dapi", trouble: "dépannage" },
    },
  };
  const T = TEXT[LANG];

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;

  // Builds an element. Text only: nothing here ever goes through innerHTML.
  function h(tag, props, ...children) {
    const node = document.createElement(tag);
    for (const [key, value] of Object.entries(props || {})) {
      if (value === false || value == null) continue;
      if (key === "class") node.className = value;
      else if (key === "text") node.textContent = value;
      else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
      else node.setAttribute(key, value === true ? "" : value);
    }
    for (const child of children) if (child != null) node.append(child);
    return node;
  }

  // One polite live region for every announcement.
  const live = h("div", { class: "sr-only", "aria-live": "polite", role: "status" });
  document.body.append(live);
  let liveTimer = 0;
  function say(message) {
    live.textContent = message;
    clearTimeout(liveTimer);
    liveTimer = setTimeout(() => { live.textContent = ""; }, 3000);
  }

  const store = {
    get(key) { try { return JSON.parse(localStorage.getItem(key)) || null; } catch { return null; } },
    set(key, value) { try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* private mode */ } },
  };

  // ---------------------------------------------------------------------------
  // Markdown output: scrollable tables, anchors, copy buttons.
  // ---------------------------------------------------------------------------
  $$(".page table").forEach((table) => {
    const wrapper = h("div", { class: "tw", tabindex: "0", role: "region", "aria-label": T.table });
    table.parentNode.insertBefore(wrapper, table);
    wrapper.append(table);
  });

  $$(".page h2[id], .page h3[id]").forEach((heading) => {
    heading.append(h("a", { class: "anchor", href: `#${heading.id}`, "aria-label": T.anchor, text: "#" }));
  });

  function addCopyButtons() {
    $$("pre").forEach((pre) => {
      if (pre.closest(".codeblock")) return;
      const wrapper = h("div", { class: "codeblock" });
      pre.parentNode.insertBefore(wrapper, pre);
      wrapper.append(pre);
      const button = h("button", { class: "copy", type: "button", text: T.copy });
      button.addEventListener("click", async () => {
        let message = T.copied;
        try {
          await navigator.clipboard.writeText(pre.innerText.replace(/\n$/, ""));
        } catch {
          const range = document.createRange();
          range.selectNodeContents(pre);
          const selection = getSelection();
          selection.removeAllRanges();
          selection.addRange(range);
          message = T.copyFailed;
        }
        button.textContent = message;
        say(message);
        setTimeout(() => { button.textContent = T.copy; }, 2200);
      });
      wrapper.append(button);
    });
  }
  addCopyButtons();

  // ---------------------------------------------------------------------------
  // Guide: a table of contents that follows the reading position.
  // ---------------------------------------------------------------------------
  const article = $(".page");
  if (article) {
    const contents = $$("h2[id]", article).filter((heading) => heading.id !== "contents" && heading.id !== "sommaire");
    if (contents.length > 3) {
      const links = new Map();
      const list = h("ol");
      contents.forEach((heading) => {
        const link = h("a", { href: `#${heading.id}`, text: heading.firstChild.textContent.trim() });
        links.set(heading, link);
        list.append(h("li", {}, link));
      });
      document.body.append(h("nav", { class: "toc", "aria-label": T.toc }, h("p", { text: T.toc }), list));
      const visible = new Set();
      const observer = new IntersectionObserver((entries) => {
        entries.forEach((entry) => (entry.isIntersecting ? visible.add(entry.target) : visible.delete(entry.target)));
        const current = contents.find((heading) => visible.has(heading));
        links.forEach((link, heading) => {
          if (heading === current) link.setAttribute("aria-current", "true");
          else link.removeAttribute("aria-current");
        });
      }, { rootMargin: "-72px 0px -65% 0px" });
      contents.forEach((heading) => observer.observe(heading));
    }

    // Troubleshooting: filter the rows of the table as you type.
    const trouble = document.getElementById(T.ids.trouble);
    const troubleWrapper = trouble && trouble.nextElementSibling;
    if (troubleWrapper && troubleWrapper.matches(".tw")) {
      const rows = $$("tbody tr", troubleWrapper);
      const count = h("p", { class: "filter-count", "aria-hidden": "true" });
      const input = h("input", { type: "search", id: "trouble-filter", placeholder: T.filterPlaceholder, autocomplete: "off" });
      const update = () => {
        const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
        let shown = 0;
        rows.forEach((row) => {
          const match = words.every((word) => row.textContent.toLowerCase().includes(word));
          row.hidden = !match;
          if (match) shown += 1;
        });
        count.textContent = words.length ? T.filterCount(shown, rows.length) : "";
        if (words.length) say(T.filterCount(shown, rows.length));
      };
      input.addEventListener("input", update);
      troubleWrapper.before(h("div", { class: "filter" },h("label", { for: "trouble-filter", text: T.filterLabel }), input, count));
    }

    // API token: tick each permission as you set it, and remember it on this device.
    const perms = document.getElementById(T.ids.perms);
    let permsTable = null;
    for (let node = perms && perms.nextElementSibling; node && node.tagName !== "H2"; node = node.nextElementSibling) {
      if (node.matches(".tw")) { permsTable = $("table", node); break; }
    }
    if (permsTable) {
      const rows = $$("tbody tr", permsTable);
      const saved = store.get("tunnelbar.perms") || [];
      const progress = h("p", { class: "perms-progress", "aria-hidden": "true" });
      const boxes = [];
      const refresh = (announce) => {
        const done = boxes.filter((box) => box.checked).length;
        const message = done === rows.length ? T.permsAll : T.permsProgress(done, rows.length);
        progress.textContent = message;
        progress.classList.toggle("complete", done === rows.length);
        if (announce) say(message);
        store.set("tunnelbar.perms", boxes.map((box, i) => (box.checked ? i : -1)).filter((i) => i >= 0));
      };
      $("thead tr", permsTable).prepend(h("th", { text: T.permsHead }));
      rows.forEach((row, index) => {
        const name = row.cells[1].textContent.trim();
        const box = h("input", { type: "checkbox", "aria-label": T.permsRow(name) });
        box.checked = saved.includes(index);
        box.addEventListener("change", () => refresh(true));
        boxes.push(box);
        row.prepend(h("td", { class: "tick" }, box));
      });
      permsTable.closest(".tw").after(progress);
      refresh(false);
    }
  }

  // ---------------------------------------------------------------------------
  // Landing: install tabs.
  // ---------------------------------------------------------------------------
  $$("[data-tabs]").forEach((group) => {
    const tabs = $$("[role=tab]", group);
    const panels = tabs.map((tab) => document.getElementById(tab.getAttribute("aria-controls")));
    const select = (index, focus) => {
      tabs.forEach((tab, i) => {
        tab.setAttribute("aria-selected", String(i === index));
        tab.tabIndex = i === index ? 0 : -1;
        panels[i].hidden = i !== index;
      });
      if (focus) tabs[index].focus();
    };
    tabs.forEach((tab, index) => {
      tab.addEventListener("click", () => select(index));
      tab.addEventListener("keydown", (event) => {
        const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
        if (step) { event.preventDefault(); select((index + step + tabs.length) % tabs.length, true); }
      });
    });
    group.classList.add("ready");
    select(0);
  });

  // ---------------------------------------------------------------------------
  // Landing: a menu bar panel you can operate.
  // ---------------------------------------------------------------------------
  const iconUrl = (document.querySelector("link[rel=icon]") || {}).href || "";
  const IDLE = 30;

  function startPanelDemo(mount) {
    const initial = () => [
      { id: "app", name: "app.example.com", kind: "domain", guard: "on", on: true },
      { id: "docs", name: "docs.example.com", kind: "domain", guard: "on", on: false },
      { id: "blog", name: "blog.example.com", kind: "domain", guard: "none", on: false },
      { id: "demo", name: "quiet-river-demo.trycloudflare.com", kind: "quick", guard: "quick", on: false },
      { id: "db", name: "postgres-staging", kind: "forward", guard: "local", on: false },
    ];
    let tunnels = initial();
    let note = {};

    const bar = h("div", { class: "mb-bar", "aria-hidden": "true" },
      h("span", { class: "mb-app", text: T.panelTitle }),
      h("span", { class: "mb-icon" }, iconUrl ? h("img", { src: iconUrl, alt: "", width: 18, height: 18 }) : null, h("b", { class: "mb-count" })));
    const title = h("div", { class: "mp-title" });
    const list = h("ul", { class: "mp-list" });
    const wait = h("button", { class: "mp-link", type: "button", text: T.wait });
    const reset = h("button", { class: "mp-link", type: "button", text: T.reset });
    const panel = h("div", { class: "mp", role: "group", "aria-label": T.demoLabel }, title, list, h("div", { class: "mp-foot" }, wait, reset));
    mount.replaceChildren(bar, panel, h("p", { class: "mp-hint", text: T.panelHint }));

    const running = () => tunnels.filter((t) => t.on).length;

    function sub(t) {
      if (note[t.id]) return { text: note[t.id].text, tone: note[t.id].tone };
      if (t.on) {
        if (t.kind === "forward") return { text: T.runningForward, tone: "ok" };
        if (t.kind === "quick") return { text: T.runningQuick, tone: "warn" };
        if (t.guard === "public") return { text: T.runningPublic, tone: "warn" };
        return { text: `${T.running} · ${T.idleNote(IDLE)}`, tone: "ok" };
      }
      if (t.guard === "none") return { text: `${T.stopped} · ${T.noProtection}`, tone: "" };
      return { text: T.stopped, tone: "" };
    }

    function render() {
      const sorted = [...tunnels].sort((a, b) => Number(b.on) - Number(a.on));
      list.replaceChildren(...sorted.map((t) => {
        const state = sub(t);
        const refused = note[t.id] && note[t.id].refused;
        const failed = refused;
        const toggle = h("button", {
          class: "sw", type: "button", role: "switch", "aria-checked": String(t.on), "aria-label": T.toggle(t.name),
        });
        toggle.addEventListener("click", () => flip(t));
        const actions = refused
          ? h("div", { class: "mp-actions" },
              h("button", { class: "mp-btn", type: "button", text: T.protectIt, onclick: () => fix(t, "on") }),
              h("button", { class: "mp-btn", type: "button", text: T.makePublic, onclick: () => fix(t, "public") }))
          : null;
        return h("li", { class: "mp-row" },
          h("span", { class: `dot ${t.on ? "on" : failed ? "bad" : ""}`, "aria-hidden": "true" }),
          h("div", { class: "mp-text" },
            h("span", { class: "mp-name" }, t.name, h("small", { text: { quick: T.kindQuick, domain: T.kindDomain, forward: T.kindForward }[t.kind] })),
            h("span", { class: `mp-sub ${state.tone}`, text: state.text }),
            actions),
          toggle);
      }));
      const n = running();
      title.textContent = T.panelRunning(n);
      bar.querySelector(".mb-count").textContent = n ? String(n) : "";
    }

    function flip(t) {
      delete note[t.id];
      if (t.on) {
        t.on = false;
      } else if (t.guard === "none") {
        note[t.id] = { text: T.refused, tone: "bad", refused: true };
        say(T.refused);
      } else {
        t.on = true;
      }
      render();
      const el = [...list.querySelectorAll(".sw")].find((b) => b.getAttribute("aria-label") === T.toggle(t.name));
      if (el) el.focus();
      say(T.panelRunning(running()));
    }

    function fix(t, how) {
      t.guard = how;
      if (how === "on") note[t.id] = { text: T.protectedNow, tone: "ok" };
      else delete note[t.id];
      render();
      const el = [...list.querySelectorAll(".sw")].find((b) => b.getAttribute("aria-label") === T.toggle(t.name));
      if (el) el.focus();
    }

    wait.addEventListener("click", () => {
      tunnels.filter((t) => t.on).forEach((t) => { t.on = false; note[t.id] = { text: t.kind === "forward" ? T.idleStoppedForward : T.idleStopped, tone: "" }; });
      render();
      say(T.panelRunning(running()));
    });
    reset.addEventListener("click", () => { tunnels = initial(); note = {}; render(); say(T.panelRunning(running())); });
    render();
  }

  const panelMount = document.getElementById("panel-demo");
  if (panelMount) {
    startPanelDemo(panelMount);
    const art = panelMount.closest(".art");
    if (art) art.classList.add("live");
  }

  // ---------------------------------------------------------------------------
  // Landing: follow one visit from the browser to your service.
  // ---------------------------------------------------------------------------
  function startFlowDemo(mount) {
    const protection = h("input", { type: "checkbox", id: "flow-prot", checked: true });
    const visitor = h("select", { id: "flow-who" },
      h("option", { value: "alice@example.com", text: T.flowAllowed }),
      h("option", { value: "mallory@example.com", text: T.flowDenied }));
    const send = h("button", { class: "btn primary", type: "button", text: T.flowSend });
    const nodes = T.nodes.map((name, i) => h("li", { class: "node" }, h("b", { text: name }), h("span", { text: T.nodeSub[i] })));
    const track = h("ol", { class: "track", "aria-hidden": "true" }, ...nodes);
    const log = h("ol", { class: "flow-log", "aria-live": "polite" });
    const status = h("span", { class: "flow-state", text: T.flowOn });
    protection.addEventListener("change", () => { status.textContent = protection.checked ? T.flowOn : T.flowOff; });
    mount.replaceChildren(
      h("div", { class: "flow-controls" },
        h("label", { class: "flow-field" }, h("span", { text: T.flowProtection }),
          h("span", { class: "flow-switch" }, protection, status)),
        h("label", { class: "flow-field" }, h("span", { text: T.flowVisitor }), visitor),
        send),
      track, log);
    mount.setAttribute("role", "group");
    mount.setAttribute("aria-label", T.flowLabel);

    let timers = [];
    function script() {
      const who = visitor.value.split("@")[0];
      const guarded = protection.checked;
      const allowed = visitor.value.startsWith("alice");
      const steps = [{ node: 0, text: T.stepOpen(visitor.value) }];
      if (!guarded) {
        steps.push({ node: 1, text: T.stepPublic, tone: "warn" });
      } else if (!allowed) {
        steps.push({ node: 1, text: T.stepAsk });
        steps.push({ node: 1, text: T.stepDenied(who), tone: "bad", stop: true });
        steps.push({ node: -1, text: T.stepNever, tone: "bad" });
        return steps;
      } else {
        steps.push({ node: 1, text: T.stepAsk });
        steps.push({ node: 1, text: T.stepOk, tone: "ok" });
      }
      steps.push({ node: 2, text: T.stepTunnel });
      steps.push({ node: 3, text: T.stepAnswer, tone: "ok" });
      if (!guarded) steps.push({ node: -1, text: T.stepWarn, tone: "warn" });
      return steps;
    }

    send.addEventListener("click", () => {
      timers.forEach(clearTimeout);
      timers = [];
      nodes.forEach((n) => n.classList.remove("on", "stop"));
      log.replaceChildren();
      send.disabled = true;
      script().forEach((step, i, all) => {
        const run = () => {
          if (step.node >= 0) {
            nodes.slice(0, step.node + 1).forEach((n) => n.classList.add("on"));
            if (step.stop) nodes[step.node].classList.add("stop");
          }
          log.append(h("li", { class: step.tone || "", text: step.text }));
          if (i === all.length - 1) send.disabled = false;
        };
        if (reduced) run(); else timers.push(setTimeout(run, i * 800));
      });
    });
  }

  const flowMount = document.getElementById("flow-demo");
  if (flowMount) startFlowDemo(flowMount);
})();
