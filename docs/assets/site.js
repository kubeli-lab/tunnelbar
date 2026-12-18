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
      menus: ["Finder", "File", "Edit", "View"], clock: "9:41",
      panelTitle: "TunnelBar", panelRunning: (n) => (n === 1 ? "1 tunnel running" : `${n} tunnels running`),
      panelHint: "Try it: flip a switch. This is a demo.",
      demoLabel: "Demo of the menu bar panel",
      stopped: "Stopped", running: "Running", starting: "Starting…",
      connected: (pod) => `Connected to ${pod}`,
      quickTarget: (target) => `Quick Tunnel to ${target}`,
      localOnly: "Local only", start: "Start", stop: "Stop",
      copyAddress: "Copy address", addressCopied: "Address copied.", dismiss: "Dismiss message", refresh: "Refresh",
      openWindow: "Open the window", settings: "Settings", quit: "Quit", quitStop: "Quit and stop tunnels",
      notProtected: "This tunnel has nothing in front of it. Edit it to give the emails allowed in, or mark it public.",
      idleStopped: (names) => `Stopped for lack of traffic: ${names}`,
      wait: "Let 30 minutes pass with no traffic", reset: "Reset the demo",
      flowLabel: "Demo of a visit to a protected tunnel",
      flowPublic: "Public: no Cloudflare Access in front", flowSending: "Sending…", flowIdle: "The result appears here.",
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
      menus: ["Finder", "Fichier", "Édition", "Présentation"], clock: "9:41",
      panelTitle: "TunnelBar", panelRunning: (n) => (n === 1 ? "1 tunnel en cours" : `${n} tunnels en cours`),
      panelHint: "Essayez : basculez un interrupteur. C'est une démo.",
      demoLabel: "Démo du panneau de la barre de menus",
      stopped: "Arrêté", running: "En cours", starting: "Démarrage…",
      connected: (pod) => `Connecté à ${pod}`,
      quickTarget: (target) => `Tunnel rapide vers ${target}`,
      localOnly: "Local uniquement", start: "Démarrer", stop: "Arrêter",
      copyAddress: "Copier l'adresse", addressCopied: "Adresse copiée.", dismiss: "Fermer le message", refresh: "Actualiser",
      openWindow: "Ouvrir la fenêtre", settings: "Réglages", quit: "Quitter", quitStop: "Quitter et arrêter les tunnels",
      notProtected: "Ce tunnel n'a rien devant lui. Modifiez-le pour indiquer les e-mails autorisés, ou marquez-le public.",
      idleStopped: (names) => `Arrêté faute de trafic : ${names}`,
      wait: "Laisser passer 30 minutes sans trafic", reset: "Réinitialiser la démo",
      flowLabel: "Démo d'une visite sur un tunnel protégé",
      flowPublic: "Public : pas de Cloudflare Access devant", flowSending: "Envoi…", flowIdle: "Le résultat s'affiche ici.",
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
        panels[i].tabIndex = 0;
      });
      if (focus) tabs[index].focus();
    };
    tabs.forEach((tab, index) => {
      tab.addEventListener("click", () => select(index));
      tab.addEventListener("keydown", (event) => {
        const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
        const edge = { Home: 0, End: tabs.length - 1 }[event.key];
        if (step) { event.preventDefault(); select((index + step + tabs.length) % tabs.length, true); }
        else if (edge !== undefined) { event.preventDefault(); select(edge, true); }
      });
    });
    group.classList.add("ready");
    select(0);
  });

  // ---------------------------------------------------------------------------
  // Landing: a menu bar panel you can operate. It mirrors the app's panel (PanelView.swift):
  // same texts, same rows, same footer. Keep it in step with app/Resources/*/Localizable.strings.
  // ---------------------------------------------------------------------------
  const SVG_NS = "http://www.w3.org/2000/svg";
  function svg(box, attrs, ...shapes) {
    const node = document.createElementNS(SVG_NS, "svg");
    node.setAttribute("viewBox", box);
    node.setAttribute("aria-hidden", "true");
    node.setAttribute("focusable", "false");
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    for (const [tag, shape] of shapes) {
      const part = document.createElementNS(SVG_NS, tag);
      for (const [key, value] of Object.entries(shape)) part.setAttribute(key, value);
      node.append(part);
    }
    return node;
  }
  const line = { fill: "none", stroke: "currentColor", "stroke-width": "1.4", "stroke-linecap": "round", "stroke-linejoin": "round" };
  const ICON = {
    laptop: () => svg("0 0 16 16", { class: "ic", ...line }, ["rect", { x: "2.5", y: "3.5", width: "11", height: "7", rx: "1" }], ["path", { d: "M1.5 12.5h13" }]),
    cloud: () => svg("0 0 16 16", { class: "ic cloud", fill: "currentColor" }, ["path", { d: "M4.5 12.5a3 3 0 0 1-.3-6A4 4 0 0 1 12 6.5a3 3 0 0 1-.5 6z" }]),
    timer: () => svg("0 0 16 16", { class: "ic", ...line }, ["circle", { cx: "8", cy: "9", r: "5" }], ["path", { d: "M8 9V6.5M6.5 1.5h3" }]),
    connector: () => svg("0 0 16 16", { class: "ic", ...line }, ["path", { d: "M5.5 1.5v3.5M10.5 1.5v3.5M4 5h8v2.5a4 4 0 0 1-8 0zM8 11.5v3" }]),
    info: () => svg("0 0 16 16", { class: "ic", ...line }, ["circle", { cx: "8", cy: "8", r: "6" }], ["path", { d: "M8 7.2v3.6M8 5v.1" }]),
    warn: () => svg("0 0 16 16", { class: "ic", fill: "currentColor" }, ["path", { d: "M8 1.8 15 14H1z" }], ["path", { d: "M8 6.2v3.6M8 11.6v.1", stroke: "var(--mp-bg)", "stroke-width": "1.5", "stroke-linecap": "round" }]),
    close: () => svg("0 0 16 16", { class: "ic", ...line }, ["path", { d: "M4 4l8 8M12 4l-8 8" }]),
    copy: () => svg("0 0 16 16", { class: "ic", ...line }, ["rect", { x: "5.5", y: "5.5", width: "8", height: "8", rx: "1.5" }], ["path", { d: "M10.5 3.5v-.5a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" }]),
    window: () => svg("0 0 16 16", { class: "ic", ...line }, ["rect", { x: "1.5", y: "2.5", width: "13", height: "11", rx: "2" }], ["path", { d: "M1.5 5.5h13" }]),
    gear: () => svg("0 0 16 16", { class: "ic", ...line }, ["circle", { cx: "8", cy: "8", r: "2.4" }], ["path", { d: "M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4" }]),
    refresh: () => svg("0 0 16 16", { class: "ic", ...line }, ["path", { d: "M13.5 8A5.5 5.5 0 1 1 11.9 4.1M13.5 2.5v3h-3" }]),
    // The menu bar icon: the app icon's shaker with its tunnel mouth (packaging/icon/AppIcon.svg).
    shaker: () => svg("82 34 92 188", { class: "mb-shaker", fill: "currentColor", "fill-rule": "evenodd" },
      ["path", { d: "M104 66 Q104 36 128 36 Q152 36 152 66 Z M90 74 H166 L174 96 H82 Z" }],
      ["path", { d: "M84 104 H172 L162 212 Q161 222 151 222 H105 Q95 222 94 212 Z M108 206 V162 A20 20 0 0 1 148 162 V206 Z" }]),
  };

  function startPanelDemo(mount) {
    const initial = () => [
      { id: "app", name: "app.example.com", kind: "domain", guard: true, on: true, url: "https://app.example.com", target: "app.example.com → localhost:3000" },
      { id: "docs", name: "docs.example.com", kind: "domain", guard: true, on: false, url: "https://docs.example.com", target: "docs.example.com → localhost:8080" },
      { id: "blog", name: "blog.example.com", kind: "domain", guard: false, on: false, url: "https://blog.example.com", target: "blog.example.com → localhost:4000" },
      { id: "demo", name: "Demo", kind: "quick", guard: true, on: false, url: "https://quiet-river-demo.trycloudflare.com", target: T.quickTarget("localhost:3000") },
      { id: "db", name: "postgres-staging", kind: "forward", guard: true, on: false, pod: "postgres-0", address: "127.0.0.1:5432", target: "postgres:5432" },
    ];
    let tunnels = initial();
    let banner = null;
    let timers = [];

    const bar = h("div", { class: "mb-bar", "aria-hidden": "true" },
      h("span", { class: "mb-menus" }, ...T.menus.map((m, i) => h(i ? "span" : "b", { text: m }))),
      h("span", { class: "mb-right" }, h("span", { class: "mb-icon" }, ICON.shaker(), h("b", { class: "mb-count" })), h("span", { text: T.clock })));
    const list = h("ul", { class: "mp-list" });
    const bannerSlot = h("div", { class: "mp-banner-slot" });
    const quit = h("span", { class: "mp-quit" });
    const head = h("div", { class: "mp-head" }, h("span", { class: "mp-title", text: T.panelTitle }), h("span", { class: "mp-icon-btn", title: T.refresh }, ICON.refresh()));
    const foot = h("div", { class: "mp-foot", "aria-hidden": "true" },
      h("span", { class: "mp-open" }, ICON.window(), T.openWindow),
      h("span", { class: "mp-icon-btn", title: T.settings }, ICON.gear()),
      quit);
    const panel = h("div", { class: "mp", role: "group", "aria-label": T.demoLabel }, head, bannerSlot, list, foot);
    const wait = h("button", { class: "btn ghost small", type: "button", text: T.wait });
    const reset = h("button", { class: "btn ghost small", type: "button", text: T.reset });
    mount.replaceChildren(bar, panel,
      h("div", { class: "mp-ctl" }, wait, reset),
      h("p", { class: "mp-hint", text: T.panelHint }));

    const active = (t) => t.on || t.starting;
    const running = () => tunnels.filter((t) => t.on).length;
    const address = (t) => (t.kind === "forward" ? t.address : t.on ? t.url : null);

    function stateLine(t) {
      if (t.starting) return T.starting;
      if (t.kind === "forward" && t.on) return T.connected(t.pod);
      if (t.on) return `${T.running} · ${t.url}`;
      return `${T.stopped} · ${t.target}`;
    }

    function badges(t) {
      const box = h("span", { class: "mp-badges", "aria-hidden": "true" });
      if (t.kind === "forward") box.append(ICON.connector(), h("span", { class: "mp-tag", text: T.localOnly }));
      else box.append(ICON.laptop());
      if (t.kind === "domain") box.append(ICON.cloud());
      if (t.kind === "quick") box.append(ICON.timer());
      return box;
    }

    function glyph(t) {
      if (t.starting) return h("span", { class: "g spin", "aria-hidden": "true" });
      return h("span", { class: `g ${t.on ? "on" : "off"}`, "aria-hidden": "true" });
    }

    function row(t) {
      const toggle = h("button", {
        class: "sw", type: "button", role: "switch", "data-id": t.id,
        "aria-checked": String(active(t)), "aria-label": t.kind === "forward" ? `${t.name} · ${T.localOnly}` : t.name,
        title: active(t) ? T.stop : T.start,
      });
      toggle.addEventListener("click", () => flip(t));
      const where = address(t);
      const copy = where
        ? h("button", { class: "mp-icon-btn", type: "button", "aria-label": T.copyAddress, title: T.copyAddress, onclick: () => show({ text: T.addressCopied }) }, ICON.copy())
        : null;
      return h("li", { class: "mp-row" },
        glyph(t),
        h("div", { class: "mp-text" },
          h("span", { class: "mp-name" }, h("span", { class: "mp-name-text", text: t.name }), badges(t)),
          h("span", { class: "mp-sub", text: stateLine(t) }),
          t.kind === "forward" ? h("span", { class: "mp-addr", text: t.address }) : null),
        copy, toggle);
    }

    function render() {
      const sorted = [...tunnels].sort((a, b) => Number(active(b)) - Number(active(a)));
      list.replaceChildren(...sorted.map(row));
      bannerSlot.replaceChildren(...(banner
        ? [h("div", { class: banner.error ? "mp-banner err" : "mp-banner" },
            banner.error ? ICON.warn() : ICON.info(),
            h("span", { class: "mp-banner-text", text: banner.text }),
            h("button", { class: "mp-icon-btn", type: "button", "aria-label": T.dismiss, title: T.dismiss, onclick: () => show(null) }, ICON.close()))]
        : []));
      const n = running();
      quit.textContent = n ? T.quitStop : T.quit;
      bar.querySelector(".mb-count").textContent = n ? String(n) : "";
      bar.classList.toggle("dim", n === 0);
    }

    function show(next) {
      banner = next;
      render();
      if (next) say(next.text);
    }

    function focusSwitch(t) {
      const el = list.querySelector(`.sw[data-id="${t.id}"]`);
      if (el) el.focus();
    }

    function flip(t) {
      if (t.starting) return;
      if (t.on) {
        t.on = false;
        banner = null;
      } else if (!t.guard) {
        show({ text: T.notProtected, error: true });
        focusSwitch(t);
        return;
      } else {
        banner = null;
        t.starting = true;
        timers.push(setTimeout(() => {
          t.starting = false;
          t.on = true;
          render();
          focusSwitch(t);
          say(T.panelRunning(running()));
        }, reduced ? 0 : 700));
      }
      render();
      focusSwitch(t);
      say(T.panelRunning(running()));
    }

    wait.addEventListener("click", () => {
      const stopped = tunnels.filter((t) => t.on);
      stopped.forEach((t) => { t.on = false; });
      if (stopped.length) show({ text: T.idleStopped(stopped.map((t) => t.name).join(", ")) });
      else render();
    });
    reset.addEventListener("click", () => {
      timers.forEach(clearTimeout);
      timers = [];
      tunnels = initial();
      banner = null;
      render();
      say(T.panelRunning(running()));
    });
    render();
  }

  const panelMount = document.getElementById("panel-demo");
  if (panelMount) {
    startPanelDemo(panelMount);
  }

  // ---------------------------------------------------------------------------
  // Landing: follow one visit from the browser to your service.
  // ---------------------------------------------------------------------------
  function startFlowDemo(mount) {
    const isPublic = h("input", { type: "checkbox", id: "flow-public" });
    const visitor = h("select", { id: "flow-who" },
      h("option", { value: "alice@example.com", text: T.flowAllowed }),
      h("option", { value: "mallory@example.com", text: T.flowDenied }));
    const send = h("button", { class: "btn primary", type: "button", text: T.flowSend });
    const nodes = T.nodes.map((name, i) => h("li", { class: "node" }, h("b", { text: name }), h("span", { text: T.nodeSub[i] })));
    const track = h("ol", { class: "track", "aria-hidden": "true" }, ...nodes);
    const log = h("ol", { class: "flow-log", "aria-live": "polite" }, h("li", { class: "idle", text: T.flowIdle }));
    mount.replaceChildren(
      h("div", { class: "flow-controls" },
        h("label", { class: "flow-field" }, h("span", { class: "flow-switch" }, isPublic, T.flowPublic)),
        h("label", { class: "flow-field" }, h("span", { text: T.flowVisitor }), visitor),
        send),
      track, log);
    mount.setAttribute("role", "group");
    mount.setAttribute("aria-label", T.flowLabel);

    let timers = [];
    function script() {
      const who = visitor.value.split("@")[0];
      const guarded = !isPublic.checked;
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
      send.textContent = T.flowSending;
      script().forEach((step, i, all) => {
        const run = () => {
          if (step.node >= 0) {
            nodes.slice(0, step.node + 1).forEach((n) => n.classList.add("on"));
            if (step.stop) nodes[step.node].classList.add("stop");
          }
          log.append(h("li", { class: step.tone || "", text: step.text }));
          if (i === all.length - 1) { send.disabled = false; send.textContent = T.flowSend; }
        };
        if (reduced) run(); else timers.push(setTimeout(run, i * 800));
      });
    });
  }

  const flowMount = document.getElementById("flow-demo");
  if (flowMount) startFlowDemo(flowMount);
})();
