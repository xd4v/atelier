// The comment tool, put in each mockup by `cargo xtask mockups` (never in the file on disk), ported
// from the site's (oyez-site, Feedback.astro): press C, or the button at the bottom right, then
// click any element and write what to change. Each note is kept by the server in
// mockups/.comments.json with where it was left (a CSS path, the element's words) and shows on the
// page as a numbered pin. The agent answers on the note; a pin with an answer you have not replied
// to is drawn hollow. A pin opens its thread, where you answer back or Resolve it, which takes it
// away; a click anywhere else closes it.
//
// Nothing is asked for again on a timer: the server pushes what changes (server-sent events). A
// page reloads when its file changes, or a file that is not a page (a style sheet, an image); the
// pins redraw when the notes change. Every tab shares one stream, kept by this same file run as a
// shared worker: a browser keeps six connections to a server, and each stream holds one.

if (typeof document === "undefined") {
  // The shared worker: one stream, told to every tab.
  const ports = new Set();
  const events = new EventSource("/__events");
  for (const kind of ["reload", "notes"]) {
    events.addEventListener(kind, (event) => {
      for (const port of ports) port.postMessage({ kind, data: event.data });
    });
  }
  self.onconnect = (connect) => {
    const port = connect.ports[0];
    ports.add(port);
    port.onmessage = (message) => {
      if (message.data === "bye") ports.delete(port);
    };
  };
} else {
  oyezFeedback();
}

function oyezFeedback() {
  const api = "/__feedback";
  const index = document.body.dataset.mockups === "index";
  const mockup = decodeURIComponent(location.pathname.slice(1));

  const follow = (onChange) => {
    if (typeof SharedWorker === "function") {
      const worker = new SharedWorker("/__tool/feedback.js", { name: "oyez-mockups" });
      worker.port.onmessage = (message) => onChange(message.data.kind, message.data.data);
      addEventListener("pagehide", () => worker.port.postMessage("bye"));
      return;
    }
    const events = new EventSource("/__events");
    for (const kind of ["reload", "notes"]) {
      events.addEventListener(kind, (event) => onChange(kind, event.data));
    }
  };

  // The index reloads on any change: a mockup added, retitled, its notes counted again.
  if (index) {
    follow(() => location.reload());
    return;
  }

  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "fb-ui fb-toggle";
  toggle.setAttribute("aria-pressed", "false");
  toggle.innerHTML = "Comment <kbd>C</kbd>";
  document.body.append(toggle);
  const ours = (element) => element.closest(".fb-ui") !== null;

  let on = false;
  let notes = [];
  let hovered = null;
  const outline = document.createElement("div");
  outline.className = "fb-ui fb-outline";
  document.body.append(outline);
  const pins = document.createElement("div");
  pins.className = "fb-ui fb-pins";
  document.body.append(pins);

  // A path that finds the element again: from the nearest ancestor with an id, each step its tag
  // and its place among its siblings of that tag.
  const pathOf = (element) => {
    const steps = [];
    let at = element;
    while (at && at !== document.body) {
      if (at.id) {
        steps.unshift(`#${CSS.escape(at.id)}`);
        break;
      }
      const tag = at.tagName.toLowerCase();
      const parent = at.parentElement;
      const same = parent ? [...parent.children].filter((child) => child.tagName === at.tagName) : [];
      steps.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(at) + 1})` : tag);
      at = parent;
    }
    return steps.join(" > ") || "body";
  };

  const wordsOf = (element) => (element.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 140);

  const place = (box, rect) => {
    box.style.top = `${rect.top + scrollY}px`;
    box.style.left = `${rect.left + scrollX}px`;
    box.style.width = `${rect.width}px`;
    box.style.height = `${rect.height}px`;
  };

  const find = (selector) => {
    try {
      return document.querySelector(selector);
    } catch {
      return null;
    }
  };

  const drawPins = () => {
    pins.replaceChildren();
    notes.forEach((note, i) => {
      const element = find(note.selector);
      if (!element) return;
      const rect = element.getBoundingClientRect();
      const pin = document.createElement("button");
      pin.type = "button";
      const last = note.replies?.at(-1);
      pin.className = last?.by === "agent" ? "fb-pin answered" : "fb-pin";
      pin.textContent = String(i + 1);
      pin.title = last ? `${note.comment}\n\n${last.by}: ${last.text}` : note.comment;
      pin.style.top = `${rect.top + scrollY - 10}px`;
      pin.style.left = `${rect.right + scrollX - 10}px`;
      pin.addEventListener("click", (event) => {
        event.stopPropagation();
        openNote(note, i, pin.getBoundingClientRect());
      });
      pins.append(pin);
    });
  };

  // What went wrong with the server, said on the page, never only in the console.
  const said = document.createElement("div");
  said.className = "fb-ui fb-failed";
  const fail = (why) => {
    said.textContent = why;
    document.body.append(said);
  };
  const ask = async (url, options) => {
    try {
      const response = await fetch(url, options);
      const body = await response.json();
      if (!response.ok) throw new Error(body.error ?? response.statusText);
      said.remove();
      return body;
    } catch (error) {
      fail(`notes: ${error.message}`);
      return null;
    }
  };
  const send = (url, method, body) =>
    ask(url, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) });

  const load = async () => {
    const all = await ask(api);
    if (!all) return;
    notes = all.filter((note) => note.mockup === mockup);
    drawPins();
  };

  let popover = null;
  const close = () => {
    popover?.remove();
    popover = null;
  };

  // A click anywhere else closes the open note, as a popover does.
  document.addEventListener(
    "mousedown",
    (event) => {
      if (popover && !popover.contains(event.target)) close();
    },
    true,
  );

  const at = (box, rect) => {
    box.style.top = `${rect.bottom + scrollY + 8}px`;
    box.style.left = `${Math.max(scrollX + 8, Math.min(rect.left + scrollX, scrollX + innerWidth - 348))}px`;
  };

  const actions = (html) => {
    const row = document.createElement("div");
    row.className = "fb-actions";
    row.innerHTML = html;
    return row;
  };

  const keys = (field, done) =>
    field.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && event.metaKey) void done();
      if (event.key === "Escape") close();
    });

  const write = (element) => {
    close();
    const box = document.createElement("form");
    box.className = "fb-ui fb-pop";
    const where = document.createElement("div");
    where.className = "fb-where";
    where.textContent = `${element.tagName.toLowerCase()} · ${wordsOf(element).slice(0, 60)}`;
    const field = document.createElement("textarea");
    field.placeholder = "What should change here?";
    field.rows = 4;
    box.append(
      where,
      field,
      actions(
        '<span class="fb-hint">⌘↵ to save · esc to cancel</span><button type="button" data-cancel>Cancel</button><button type="submit">Save</button>',
      ),
    );
    at(box, element.getBoundingClientRect());
    document.body.append(box);
    popover = box;
    field.focus();
    const submit = async () => {
      const comment = field.value.trim();
      if (!comment) return close();
      const note = await send(api, "POST", { mockup, selector: pathOf(element), text: wordsOf(element), comment });
      if (note) close();
    };
    box.addEventListener("submit", (event) => {
      event.preventDefault();
      void submit();
    });
    keys(field, submit);
    box.querySelector("[data-cancel]").addEventListener("click", close);
  };

  const line = (by, text) => {
    const said = document.createElement("div");
    said.className = `fb-said fb-${by}`;
    const who = document.createElement("span");
    who.textContent = by === "agent" ? "agent" : "you";
    const words = document.createElement("p");
    words.textContent = text;
    said.append(who, words);
    return said;
  };

  const openNote = (note, i, rect) => {
    close();
    const box = document.createElement("form");
    box.className = "fb-ui fb-pop";
    const where = document.createElement("div");
    where.className = "fb-where";
    where.textContent = `${i + 1} · ${note.text || note.selector}`;
    const thread = document.createElement("div");
    thread.className = "fb-thread";
    thread.append(line("you", note.comment), ...(note.replies ?? []).map((reply) => line(reply.by, reply.text)));
    const field = document.createElement("textarea");
    field.placeholder = "Reply";
    field.rows = 2;
    box.append(
      where,
      thread,
      field,
      actions('<button type="button" data-resolve>Resolve</button><button type="submit">Reply</button>'),
    );
    at(box, rect);
    document.body.append(box);
    popover = box;
    const reply = async () => {
      const text = field.value.trim();
      if (!text) return;
      if (await send(`${api}/reply`, "POST", { id: note.id, text, by: "you" })) close();
    };
    box.addEventListener("submit", (event) => {
      event.preventDefault();
      void reply();
    });
    keys(field, reply);
    box.querySelector("[data-resolve]").addEventListener("click", async () => {
      if (await ask(`${api}?id=${encodeURIComponent(note.id)}`, { method: "DELETE" })) close();
    });
  };

  const setMode = (value) => {
    on = value;
    document.documentElement.classList.toggle("fb-on", on);
    toggle.setAttribute("aria-pressed", String(on));
    if (!on) {
      outline.style.display = "none";
      hovered = null;
    }
  };

  toggle.addEventListener("click", () => setMode(!on));
  addEventListener("keydown", (event) => {
    const typing = event.target?.closest?.("input, textarea, [contenteditable]");
    if (typing || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "c" || event.key === "C") setMode(!on);
    if (event.key === "Escape") {
      close();
      setMode(false);
    }
  });

  document.addEventListener(
    "mousemove",
    (event) => {
      if (!on) return;
      const element = event.target;
      if (ours(element) || element === hovered) return;
      hovered = element;
      outline.style.display = "block";
      place(outline, element.getBoundingClientRect());
    },
    true,
  );

  // In comment mode a click leaves a note instead of doing what it would do.
  document.addEventListener(
    "click",
    (event) => {
      const element = event.target;
      if (!on || ours(element)) return;
      event.preventDefault();
      event.stopPropagation();
      setMode(false);
      write(element);
    },
    true,
  );

  follow((kind, file) => {
    if (kind === "notes") void load();
    else if (file === mockup || !file.endsWith(".html")) location.reload();
  });
  addEventListener("resize", drawPins);
  addEventListener("load", drawPins);
  document.fonts?.ready.then(drawPins);
  void load();
}
