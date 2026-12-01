"use strict";

const byId = (id) => document.getElementById(id);
const count = (number) => number.toLocaleString();
const plural = (number, word) => count(number) + " " + word + (number === 1 ? "" : "s");
const localDate = new Intl.DateTimeFormat(undefined, {month: "short", day: "numeric", year: "numeric", timeZone: "America/Los_Angeles"});
const localTime = new Intl.DateTimeFormat(undefined, {hour: "numeric", minute: "2-digit"});
const fullTime = new Intl.DateTimeFormat(undefined, {
  year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit",
  second: "2-digit", timeZoneName: "short"
});
const eventNames = {read: "Read", invoke: "Invocation", automatic: "Automatic delivery"};
const state = {
  period: "week", view: "skills", data: null, harness: "", agent: "", query: "",
  useFilter: "all", skill: null, skillPage: 0, detailPage: 0, mode: "chats",
  activityPage: 0, chatPage: 0, ledgerPage: 0, chat: null, activitySkill: null, kind: ""
};
const cache = new Map();
let request = null;
let timer = null;
let fingerprint = "";
let preview = null;

// API strings always enter the DOM as text. Paths and session identifiers are display data.
function el(tag, className, ...children) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  for (const child of children) {
    if (child !== null && child !== undefined) node.append(child);
  }
  return node;
}

function button(label, className, action, key) {
  const node = el("button", className, label);
  node.type = "button";
  node.addEventListener("click", action);
  if (key) node.dataset.focus = key;
  return node;
}

function options(select, entries, value) {
  const frag = document.createDocumentFragment();
  for (const [key, label] of entries) frag.append(new Option(label, key));
  select.replaceChildren(frag);
  select.value = value;
}

function selector(label, entries, value, change) {
  const select = el("select");
  select.setAttribute("aria-label", label);
  select.dataset.focus = label;
  options(select, entries, value);
  select.addEventListener("change", () => change(select.value));
  return select;
}

function timestamp(at) {
  if (!Number.isFinite(at) || at <= 0) return el("span", "meta", "Unknown time");
  const date = new Date(at * 1000);
  const node = el("time", "trace-time", date.toLocaleDateString(undefined, {month: "short", day: "numeric"}) + ", " + localTime.format(date));
  node.dateTime = date.toISOString();
  node.title = fullTime.format(date);
  return node;
}

function empty(title, description) {
  return el("div", "empty", el("h3", "", title), description);
}

function panelHead(title, right) {
  return el("header", "panel-head", el("h2", "", title), right);
}

function table(columns, rows, className = "") {
  const node = el("table", className);
  const head = el("tr");
  for (const column of columns) {
    const numeric = typeof column !== "string";
    const cell = el("th", numeric ? "num" : "", numeric ? column.label : column);
    cell.scope = "col";
    head.append(cell);
  }
  node.append(el("thead", "", head), el("tbody", "", ...rows));
  return el("div", "table-wrap", node);
}

function td(...content) { return el("td", "", ...content); }
function num(value) { return el("td", "num", count(value)); }
function muted(text) { return el("span", "secondary", text); }
function token(text, className = "") { return el("span", "token " + className, text); }
function isAutomatic(event) { return event.kind === "automatic"; }
function chatKey(event) { return JSON.stringify([event.harness, event.chatId || event.chat || event.id]); }

function grouping(events, key) {
  const grouped = new Map();
  for (const event of events) {
    const id = key(event);
    if (!grouped.has(id)) grouped.set(id, []);
    grouped.get(id).push(event);
  }
  return grouped;
}

function totals(events) {
  const reads = events.filter((e) => e.kind === "read").length;
  const calls = events.filter((e) => e.kind === "invoke").length;
  return {reads, calls, direct: reads + calls, auto: events.filter(isAutomatic).length};
}

function paginate(items, key, size, onChange) {
  const last = Math.max(0, Math.ceil(items.length / size) - 1);
  state[key] = Math.min(Math.max(state[key], 0), last);
  const start = state[key] * size;
  const slice = items.slice(start, start + size);
  if (items.length <= size) return {items: slice, footer: null};
  const prev = button("Previous", "", () => { state[key]--; onChange(); }, key + "-prev");
  const next = button("Next", "", () => { state[key]++; onChange(); }, key + "-next");
  prev.disabled = state[key] === 0;
  next.disabled = state[key] === last;
  const summary = count(start + 1) + "–" + count(start + slice.length) + " of " + count(items.length);
  return {items: slice, footer: el("div", "pager", el("span", "", summary), prev, next)};
}

function rememberFocus(render) {
  const active = document.activeElement;
  const key = active?.dataset.focus;
  const selection = active?.type === "search" ? [active.selectionStart, active.selectionEnd] : null;
  render();
  if (!key || active.isConnected) return;
  const replacement = Array.from(byId("content").querySelectorAll("[data-focus]")).find((e) => e.dataset.focus === key);
  if (replacement && !replacement.disabled) {
    replacement.focus({preventScroll: true});
    if (selection) replacement.setSelectionRange(...selection);
  }
}

function visibleEvents() {
  return state.data.events.filter((e) => (!state.harness || e.harness === state.harness) && (!state.agent || e.agent === state.agent));
}

function visibleSkills(events) {
  if (!state.harness) return state.data.skills;
  const observed = new Set(events.map((e) => e.skill));
  return state.data.skills.filter((s) => s.harnesses.includes(state.harness) || observed.has(s.id));
}

function updateSelectors() {
  const {data} = state;
  const harnesses = new Set(data.harnesses.map((h) => h.name));
  data.skills.forEach((s) => s.harnesses.forEach((h) => harnesses.add(h)));
  data.events.forEach((e) => harnesses.add(e.harness));
  data.hooks.forEach((h) => harnesses.add(h.harness));
  // Keep a chosen filter on a quieter period so its absence is visible.
  if (state.harness) harnesses.add(state.harness);
  const agents = new Set(data.events.filter((e) => !state.harness || state.harness === e.harness).map((e) => e.agent));
  if (state.agent) agents.add(state.agent);
  function choices(values, first) {
    return [["", first], ...Array.from(values).filter(Boolean).sort().map((v) => [v, v])];
  }
  options(byId("harness"), choices(harnesses, "All harnesses"), state.harness);
  options(byId("agent"), choices(agents, "All agents"), state.agent);
  byId("agent-field").hidden = state.view === "hooks";
  byId("reset").hidden = !(state.harness || (state.view !== "hooks" && state.agent));
}

function renderMetrics(events) {
  const tally = totals(events);
  const directSkillIds = new Set(events.filter((e) => !isAutomatic(e)).map((e) => e.skill));
  const inventorySize = visibleSkills(events).length;
  const metric = (label, number, detail) => el("div", "metric", el("p", "metric-label", label),
    el("strong", "", count(number)), el("span", "metric-sub", detail));
  byId("metrics").replaceChildren(
    metric("Skills with direct activity", directSkillIds.size, "of " + plural(inventorySize, "listed skill")),
    metric("Direct activity", tally.direct, plural(tally.reads, "read") + " · " + plural(tally.calls, "invocation")),
    metric("Conversations", new Set(events.map(chatKey)).size, "with observed skill activity"),
    metric("Automatic deliveries", tally.auto, "recorded separately from direct use")
  );
}

function chatName(group) { return group[0].chat || "Untitled conversation"; }
function agentsIn(events) { return Array.from(new Set(events.map((e) => e.agent))).sort().join(", "); }
function scrollToDetail(id) {
  const section = byId(id);
  if (section && window.matchMedia("(max-width: 730px)").matches) {
    section.tabIndex = -1;
    section.focus({preventScroll: true});
    section.scrollIntoView({block: "start"});
  }
}

function inspectSkill(id) {
  state.view = "skills";
  state.skill = id;
  state.query = "";
  state.useFilter = "all";
  state.detailPage = 0;
  const events = visibleEvents();
  const ranked = rankSkills(visibleSkills(events), grouping(events, (e) => e.skill));
  state.skillPage = Math.max(0, Math.floor(ranked.findIndex((s) => s.skill.id === id) / 10));
  render();
  scrollToDetail("skill-detail");
}

function inspectConversation(events, skillId = null) {
  state.view = "activity";
  state.mode = "chats";
  state.activitySkill = skillId;
  state.chat = chatKey(events[0]);
  openPreview(events[0]);
  state.kind = "";
  state.chatPage = 0;
  state.ledgerPage = 0;
  const all = visibleEvents().filter((e) => !skillId || skillId === e.skill);
  state.activityPage = Math.max(0, Math.floor(Array.from(grouping(all, chatKey).keys()).indexOf(state.chat) / 8));
  render();
  scrollToDetail("conversation-detail");
}

function rankSkills(skills, grouped) {
  return skills.map((skill) => {
    const events = grouped.get(skill.id) || [];
    return {skill, events, ...totals(events)};
  }).sort((a, b) => b.direct - a.direct || b.auto - a.auto || a.skill.name.localeCompare(b.skill.name) || a.skill.id.localeCompare(b.skill.id));
}

function activityNote(tally) {
  const pieces = [];
  for (const [n, label] of [[tally.reads, "read"], [tally.calls, "invocation"], [tally.auto, "automatic delivery"]]) {
    if (n) pieces.push(label === "automatic delivery" ? count(n) + " automatic " + (n === 1 ? "delivery" : "deliveries") : plural(n, label));
  }
  return pieces.join(" · ");
}

function chatLink(group, action, key) {
  const result = button(chatName(group), "name-button", action, key);
  if (group[0].chatId) result.title = group[0].chatId;
  return result;
}

function renderSkillDetail(record) {
  const detail = el("article", "panel detail");
  detail.id = "skill-detail";
  if (!record) {
    detail.append(empty("Skill detail", "Select a skill to inspect its trigger and activity."));
    return detail;
  }
  const {skill, events, direct, auto} = record;
  const chats = Array.from(grouping(events, chatKey).values());
  const stat = (value, label) => el("span", "stat-inline", el("b", "", count(value)), " " + label);
  detail.append(el("header", "detail-top", el("span", "eyebrow", "Selected skill"), el("h2", "", skill.name),
    el("p", "meta", [skill.status, ...skill.harnesses].filter(Boolean).join(" · ")),
    el("div", "stats-inline", stat(direct, "direct"), stat(auto, "automatic"), stat(chats.length, chats.length === 1 ? "conversation" : "conversations"))));
  detail.append(el("section", "detail-block", el("h3", "", "Trigger"), el("p", "", skill.trigger || "No trigger description available."),
    skill.source ? el("p", "path", skill.source) : null));
  detail.append(el("h3", "section-caption", "Conversation history"));
  if (!chats.length) {
    detail.append(empty("No observed activity", "No matching read, invocation or automatic delivery was recorded for this selection."));
    return detail;
  }
  const page = paginate(chats, "detailPage", 5, render);
  const rows = page.items.map((group) => {
    const first = group[0];
    const info = chatLink(group, () => inspectConversation(group, skill.id), "history:" + chatKey(first));
    return el("tr", "", td(info, muted(first.harness + " · " + agentsIn(group))), td(activityNote(totals(group))), td(timestamp(first.at)));
  });
  detail.append(table(["Conversation", "Observed activity", "Last seen"], rows));
  if (page.footer) detail.append(page.footer);
  return detail;
}

function attribution(events) {
  const body = el("details", "panel after-list attribution");
  body.open = state.attributionOpen === true;
  body.addEventListener("toggle", () => { if (body.isConnected) state.attributionOpen = body.open; });
  body.append(el("summary", "attribution-heading", "Usage by harness and agent"));
  const groups = Array.from(grouping(events, (e) => JSON.stringify([e.harness, e.agent])).values());
  groups.sort((a, b) => b.filter((e) => !isAutomatic(e)).length - a.filter((e) => !isAutomatic(e)).length || b.length - a.length);
  const rows = groups.map((group) => {
    const first = group[0];
    const tally = totals(group);
    return el("tr", "", td(first.harness), td(first.agent), num(tally.reads), num(tally.calls), num(tally.auto), num(new Set(group.map(chatKey)).size));
  });
  if (rows.length) body.append(table(["Harness", "Agent", {label: "Reads"}, {label: "Invocations"}, {label: "Automatic"}, {label: "Chats"}], rows));
  else body.append(empty("No activity to attribute", "Try another period or filter."));
  return body;
}

function renderSkills(events) {
  const grouped = grouping(events, (e) => e.skill);
  const inventory = visibleSkills(events);
  const nameCounts = new Map();
  for (const skill of inventory) nameCounts.set(skill.name, (nameCounts.get(skill.name) || 0) + 1);
  const ranked = rankSkills(inventory, grouped);
  const query = state.query.trim().toLowerCase();
  const filtered = ranked.filter(({skill, events, direct}) => {
    if (state.useFilter === "direct" && !direct) return false;
    if (state.useFilter === "automatic" && (direct || !events.length)) return false;
    if (state.useFilter === "unused" && events.length) return false;
    return !query || [skill.name, skill.id, skill.trigger, skill.source].some((v) => String(v || "").toLowerCase().includes(query));
  });
  const page = paginate(filtered, "skillPage", 10, render);
  let selected = filtered.find((item) => item.skill.id === state.skill);
  if (!selected) selected = page.items[0];
  state.skill = selected?.skill.id || null;
  const inventoryPanel = el("section", "panel", panelHead("Skill inventory", el("span", "meta", plural(filtered.length, "skill"))));
  const search = el("input", "search");
  search.type = "search";
  search.placeholder = "Search skills or triggers";
  search.setAttribute("aria-label", "Search skills or triggers");
  search.dataset.focus = "search";
  search.value = state.query;
  search.addEventListener("input", () => { state.query = search.value; state.skillPage = 0; state.detailPage = 0; render(); });
  const filter = selector("Skill activity", [["all", "All skills"], ["direct", "Used directly"], ["automatic", "Automatic only"], ["unused", "No activity"]], state.useFilter, (next) => {
    state.useFilter = next; state.skillPage = 0; state.detailPage = 0; render();
  });
  inventoryPanel.append(el("div", "controls", search, filter));
  if (page.items.length) {
    const rows = page.items.map(({skill, events: skillEvents, direct, auto}) => {
      const choose = button(skill.name, "name-button", () => {
        state.skill = skill.id; state.detailPage = 0; render(); scrollToDetail("skill-detail");
      }, "skill:" + skill.id);
      choose.setAttribute("aria-pressed", String(skill.id === state.skill));
      const scope = skill.harnesses.join(" · ");
      const provenance = nameCounts.get(skill.name) > 1 ? [scope, skill.source].filter(Boolean).join(" · ") : scope || skill.source;
      const row = el("tr", skill.id === state.skill ? "selected" : "",
        td(choose, muted(provenance)), num(direct), num(auto), num(new Set(skillEvents.map(chatKey)).size));
      return row;
    });
    inventoryPanel.append(table(["Skill", {label: "Direct"}, {label: "Auto"}, {label: "Chats"}], rows));
    if (page.footer) inventoryPanel.append(page.footer);
  } else {
    inventoryPanel.append(empty("No matching skills", state.query || state.useFilter !== "all" ? "Try another search or choose All skills." : "No skills were found for the selected harness."));
  }
  return [el("div", "split", inventoryPanel, renderSkillDetail(selected)), attribution(events)];
}

function eventTable(events, pageKey, showConversation) {
  const page = paginate(events, pageKey, 20, render);
  const names = new Map(state.data.skills.map((s) => [s.id, s.name]));
  const rows = page.items.map((e) => {
    const choose = button(names.get(e.skill) || e.skill, "name-button", () => inspectSkill(e.skill), "event-skill:" + e.id);
    const columns = [td(timestamp(e.at)), td(choose), td(token(eventNames[e.kind] || e.kind, isAutomatic(e) ? "auto" : "direct"))];
    columns.push(td(e.agent, muted(e.harness)));
    if (showConversation) columns.push(td(chatLink([e], () => inspectConversation([e]), "event-chat:" + e.id)));
    return el("tr", "", ...columns);
  });
  const headers = ["Time", "Skill", "Evidence", "Agent / harness"];
  if (showConversation) headers.push("Conversation");
  return el("div", "", table(headers, rows), page.footer);
}

function clearPreview() {
  preview?.controller?.abort();
  preview = null;
  byId("excerpt-feedback").textContent = "";
}

function previewKey(event) {
  return typeof event.chatKey === "string" && /^[A-Za-z0-9_-]+$/.test(event.chatKey) ? event.chatKey : null;
}

function openPreview(event) {
  const id = chatKey(event);
  const key = previewKey(event);
  if (preview?.id === id && preview.key === key) return;
  clearPreview();
  preview = {id, key, status: "unavailable", messages: [], controller: null, latestEvent: event.id};
  if (key) fetchPreview(preview);
}

async function fetchPreview(target) {
  if (target !== preview || !target.key || target.controller) return;
  target.status = "loading";
  const controller = new AbortController();
  target.controller = controller;
  const timer = setTimeout(() => controller.abort(), 20000);
  updatePreviewRegion(target);
  try {
    const response = await fetch("/api/chat-preview?key=" + encodeURIComponent(target.key), {signal: controller.signal, cache: "no-store"});
    if (!response.ok) throw new Error("Preview unavailable");
    const data = await response.json();
    if (target !== preview) return;
    if (!["available", "unavailable"].includes(data.state) || !Array.isArray(data.messages)) throw new Error("Invalid preview");
    target.messages = [];
    if (data.state === "available") {
      for (let i = 0; i + 1 < data.messages.length; i += 2) {
        const question = data.messages[i];
        const answer = data.messages[i + 1];
        if (question?.role === "user" && answer?.role === "assistant" && typeof question.text === "string" &&
            typeof answer.text === "string" && question.text.trim() && answer.text.trim()) target.messages.push(question, answer);
      }
      target.messages = target.messages.slice(-4);
    }
    target.status = data.state === "unavailable" ? "unavailable" : target.messages.length ? "ready" : "empty";
  } catch {
    if (target === preview) target.status = "error";
  } finally {
    clearTimeout(timer);
    target.controller = null;
    if (target === preview) {
      updatePreviewRegion(target);
      byId("excerpt-feedback").textContent = target.status === "ready"
        ? plural(target.messages.length / 2, "exchange") + " loaded." : "Conversation excerpts are unavailable.";
    }
  }
}

function updatePreviewRegion(target) {
  const slot = byId("chat-excerpts");
  if (slot && slot.dataset.chat === target.id) rememberFocus(() => slot.replaceChildren(...previewContent(target)));
}

function previewContent(target) {
  const status = {
    loading: "Loading excerpts…", error: target.messages.length ? "Refresh failed. Showing the last excerpts loaded." : "The transcript could not be loaded.",
    unavailable: "No excerpts are available from this transcript.", empty: "No completed exchanges were found."
  };
  const label = target.status === "error" ? "Try again" : "Refresh excerpts";
  const heading = el("header", "excerpt-heading", el("h3", "", "Conversation excerpts"));
  if (target.key) {
    const refresh = button(label, "text-button", () => fetchPreview(target), "read-excerpts");
    refresh.setAttribute("aria-disabled", String(Boolean(target.controller)));
    heading.append(refresh);
  }
  const result = [heading, el("p", "meta excerpt-caption", "Up to two latest completed exchanges, across all dates.")];
  if (target.status !== "ready") {
    const note = el("p", "excerpt-status", status[target.status]);
    note.setAttribute("role", "status");
    result.push(note);
  }
  for (const m of target.messages) {
    result.push(el("div", "excerpt-message " + (m.role === "user" ? "question" : "answer"),
      el("b", "excerpt-speaker", m.role === "user" ? "You" : "Assistant"), el("p", "", m.text)));
  }
  return result;
}

function conversationPreview(group) {
  const first = group[0];
  const section = el("section", "chat-excerpts");
  section.id = "chat-excerpts";
  section.dataset.chat = chatKey(first);
  section.setAttribute("aria-label", "Conversation excerpts");
  if (preview && (preview.id !== section.dataset.chat || preview.key !== previewKey(first))) clearPreview();
  if (preview) {
    if (preview.latestEvent !== first.id && preview.key) {
      preview.latestEvent = first.id;
      fetchPreview(preview);
    }
    section.append(...previewContent(preview));
  } else {
    section.append(el("header", "excerpt-heading", el("h3", "", "Conversation excerpts"),
      button("Read excerpts", "text-button", () => { openPreview(first); render(); }, "read-excerpts")));
  }
  return section;
}

function renderActivity(events) {
  const panel = el("section", "panel");
  const modes = el("div", "mode");
  for (const [key, label] of [["chats", "By conversation"], ["events", "All events"]]) {
    const choice = button(label, "", () => { state.mode = key; render(); }, "mode:" + key);
    choice.setAttribute("aria-pressed", String(state.mode === key));
    modes.append(choice);
  }
  panel.append(panelHead("Observed activity", modes));
  const kind = selector("Evidence type", [["", "All evidence"], ["read", "Reads"], ["invoke", "Invocations"], ["automatic", "Automatic deliveries"]], state.kind, (value) => {
    state.kind = value; state.activityPage = 0; state.chatPage = 0; state.ledgerPage = 0; render();
  });
  const controls = el("div", "controls", kind);
  if (state.activitySkill) {
    const name = state.data.skills.find((s) => s.id === state.activitySkill)?.name || state.activitySkill;
    controls.append(el("span", "meta", "Skill · " + name), button("Show all skills", "text-button", () => {
      state.activitySkill = null; state.activityPage = 0; state.chatPage = 0; state.ledgerPage = 0; render();
    }, "all-evidence-skills"));
  }
  panel.append(controls);
  const matching = events.filter((e) => (!state.kind || state.kind === e.kind) && (!state.activitySkill || state.activitySkill === e.skill));
  if (!matching.length) {
    clearPreview();
    panel.append(empty("No events in this selection", "Change the period or filters to look for recorded activity."));
    return [panel];
  }
  if (state.mode === "events") {
    panel.append(eventTable(matching, "ledgerPage", true));
    return [panel, attribution(matching)];
  }
  const chats = Array.from(grouping(matching, chatKey).values());
  const page = paginate(chats, "activityPage", 8, render);
  let selected = chats.find((group) => chatKey(group[0]) === state.chat);
  if (!selected) selected = page.items[0];
  state.chat = chatKey(selected[0]);
  const rows = page.items.map((group) => {
    const first = group[0];
    const id = chatKey(first);
    const tally = totals(group);
    const link = chatLink(group, () => { state.chat = id; state.chatPage = 0; openPreview(first); render(); scrollToDetail("conversation-detail"); }, "chat:" + id);
    link.setAttribute("aria-pressed", String(id === state.chat));
    return el("tr", id === state.chat ? "selected" : "", td(link, muted(first.harness + " · " + agentsIn(group))),
      num(tally.direct), num(tally.auto), td(timestamp(first.at)));
  });
  panel.append(table(["Conversation", {label: "Direct"}, {label: "Auto"}, "Last seen"], rows));
  if (page.footer) panel.append(page.footer);
  const detail = el("article", "panel detail");
  detail.id = "conversation-detail";
  detail.append(el("header", "detail-top", el("span", "eyebrow", "Selected conversation"),
    el("h2", "", chatName(selected)), el("p", "meta", selected[0].harness + " · " + agentsIn(selected) + " · " + plural(selected.length, "event")),
    selected[0].chatId ? muted(selected[0].chatId) : null),
    conversationPreview(selected), el("h3", "section-caption", "Recorded skill activity"),
    eventTable(selected, "chatPage", false));
  return [el("div", "split", panel, detail), attribution(matching)];
}

function renderHooks() {
  const harnesses = state.data.harnesses.filter((h) => !state.harness || state.harness === h.name);
  const cards = el("section", "harness-grid");
  cards.setAttribute("aria-label", "Harness status");
  for (const h of harnesses) {
    const group = (label, main, note) => [
      el("dt", "", label), el("dd", "", main || "Unknown", note ? muted(note) : null)
    ];
    const dl = el("dl", "", ...group("Configuration", token(h.status || "Unknown"), h.detail),
      ...group("Activity evidence", token(h.activityStatus || "Unknown"), h.activityDetail),
      ...group("Latest activity in inspected logs", h.lastSeen ? timestamp(h.lastSeen) : "No timestamp available"));
    cards.append(el("article", "panel harness-card", el("h3", "", h.name), dl));
  }
  if (!harnesses.length) cards.append(empty("No harness status available", "No configuration records matched this selection."));
  const hooks = state.data.hooks.filter((h) => !state.harness || state.harness === h.harness);
  const panel = el("section", "panel", panelHead("Hook inventory", el("span", "meta", plural(hooks.length, "hook"))),
    el("p", "hook-desc meta", "Configuration reflects the current files. Run evidence covers the selected period."));
  if (hooks.length) {
    const rows = hooks.map((h) => {
      const evidence = h.lastSeen ? timestamp(h.lastSeen) : "No run recorded in this period";
      return el("tr", "", td(el("b", "", h.name || h.id), muted(h.harness), h.source ? muted(h.source) : null),
        td(h.event || "Unknown event", h.matcher ? muted("Matcher · " + h.matcher) : null),
        td(token(h.status || "Unknown"), h.detail ? muted(h.detail) : null),
        td(evidence, h.lastResult ? muted(h.lastResult) : null));
    });
    panel.append(table(["Hook / harness", "Trigger", "Configuration", "Latest run evidence"], rows, "hook-table"));
  } else panel.append(empty("No hooks found", "No hook configurations were returned for this harness."));
  return [cards, panel];
}

function showPeriod() {
  const period = state.data.period;
  const start = new Date(period.start * 1000);
  const end = new Date((period.end - 1) * 1000);
  const validDates = Number.isFinite(start.getTime()) && Number.isFinite(end.getTime());
  let label = period.label || byId("period").selectedOptions[0].textContent;
  if (validDates) {
    const dates = localDate.formatRange ? localDate.formatRange(start, end < start ? start : end) : localDate.format(start) + " – " + localDate.format(end);
    label = dates;
  }
  byId("date-line").textContent = label;
}

function render() {
  if (preview && (state.view !== "activity" || state.mode !== "chats")) clearPreview();
  rememberFocus(() => {
    for (const nav of byId("navigation").querySelectorAll("button")) {
      if (nav.dataset.view === state.view) nav.setAttribute("aria-current", "page");
      else nav.removeAttribute("aria-current");
    }
    if (!state.data) return;
    updateSelectors();
    showPeriod();
    const limited = state.data.harnesses.filter((h) => (!state.harness || state.harness === h.name)
      && ["partial", "unavailable"].includes(String(h.activityStatus).toLowerCase()));
    const coverage = byId("coverage-alert");
    coverage.hidden = state.view === "hooks" || !limited.length;
    if (!coverage.hidden) {
      coverage.replaceChildren("Limited activity coverage · " + limited.map((h) => h.name + " (" + h.activityStatus + ")").join(", ") + ". ",
        button("View source details", "text-button", () => { state.view = "hooks"; render(); }, "source-details"));
    }
    byId("filter-row").hidden = false;
    byId("metrics").hidden = state.view === "hooks";
    const events = visibleEvents();
    if (state.view !== "hooks") renderMetrics(events);
    let nodes;
    if (state.view === "hooks") nodes = renderHooks();
    else if (state.view === "activity") nodes = renderActivity(events);
    else nodes = renderSkills(events);
    byId("content").replaceChildren(...nodes);
    const notes = [
      "Counts cover skills in the current inventory. Removing a skill can change past totals.",
      "Direct activity counts recorded reads and invocations. Automatic startup deliveries have a separate count. A read alone cannot establish how much a skill helped.",
      "Periods follow Pacific time. Event timestamps use your browser’s time zone.",
      ...state.data.notes
    ];
    byId("source-notes").replaceChildren(...notes.map((note) => el("li", "", note)));
    byId("sources").hidden = false;
  });
}

function blank(title, description) {
  byId("metrics").hidden = true;
  byId("coverage-alert").hidden = true;
  byId("filter-row").hidden = true;
  byId("sources").hidden = true;
  byId("date-line").textContent = byId("period").selectedOptions[0].textContent;
  byId("content").replaceChildren(el("div", "initial", empty(title, description)));
}

function connection(label, css, message) {
  const sync = byId("sync");
  if (sync.textContent !== label) sync.textContent = label;
  sync.className = "sync-state " + css;
  byId("notice").hidden = !message;
  byId("notice").textContent = message || "";
  const generated = state.data?.generatedAt;
  byId("updated").textContent = generated ? "Updated " + localTime.format(new Date(generated * 1000)) : "";
  byId("updated").title = generated ? fullTime.format(new Date(generated * 1000)) : "";
}

function normalize(raw, period) {
  if (!raw.period || raw.period.key !== period || !Number.isFinite(raw.generatedAt)
    || !["skills", "events", "hooks", "harnesses", "notes"].every((k) => Array.isArray(raw[k]))) {
    throw new Error("Incomplete dashboard response");
  }
  const skills = raw.skills.map((s) => ({...s, id: String(s.id), name: String(s.name || s.id), harnesses: Array.isArray(s.harnesses) ? s.harnesses : []}));
  const events = raw.events.map((e) => ({...e, skill: String(e.skill), agent: e.agent || "Unattributed", harness: e.harness || "Unknown harness"})).sort((a, b) => b.at - a.at);
  const bySkill = new Map(skills.map((s) => [s.id, s]));
  for (const e of events) {
    if (!bySkill.has(e.skill)) {
      const unknown = {id: e.skill, name: e.skill, source: "", trigger: "", harnesses: []};
      skills.push(unknown);
      bySkill.set(e.skill, unknown);
    }
  }
  return {...raw, skills, events};
}

async function refresh() {
  clearTimeout(timer);
  if (request) request.abort();
  const controller = new AbortController();
  request = controller;
  const period = state.period;
  const timeout = setTimeout(() => controller.abort(), 90000);
  try {
    const response = await fetch("/api/dashboard?period=" + encodeURIComponent(period), {signal: controller.signal, cache: "no-store"});
    if (!response.ok) throw new Error("HTTP " + response.status);
    const data = normalize(await response.json(), period);
    if (request !== controller || period !== state.period) return;
    cache.set(period, data);
    state.data = data;
    const contentId = JSON.stringify([data.period.key, data.period.start, localDate.format(data.period.end * 1000), data.skills, data.events, data.hooks, data.harnesses, data.notes]);
    if (contentId !== fingerprint) { fingerprint = contentId; render(); }
    const stale = Date.now() / 1000 - data.generatedAt > Math.max(120, (data.refreshSeconds || 15) * 4);
    connection(stale ? "Delayed" : "Live", stale ? "offline" : "live", stale ? "The latest snapshot is from " + fullTime.format(new Date(data.generatedAt * 1000)) + "." : "");
  } catch (error) {
    if (request !== controller || period !== state.period) return;
    if (!state.data) blank("Dashboard unavailable", "Use Refresh to reconnect to the local monitor.");
    connection(state.data ? "Showing saved snapshot" : "Disconnected", "offline", state.data
      ? "The monitor could not refresh. Showing the last successful snapshot for this period."
      : "The local activity endpoint did not return a usable snapshot.");
  } finally {
    clearTimeout(timeout);
    if (request === controller) {
      request = null;
      const seconds = Math.max(5, Number(state.data?.refreshSeconds) || 15);
      timer = setTimeout(refresh, seconds * 1000);
    }
  }
}

function resetPages() { state.skillPage = 0; state.detailPage = 0; state.activityPage = 0; state.chatPage = 0; state.ledgerPage = 0; }
byId("period").addEventListener("change", () => {
  clearPreview();
  state.period = byId("period").value;
  state.data = cache.get(state.period) || null;
  fingerprint = "";
  resetPages();
  if (state.data) render();
  else blank("Loading activity…", "Reading the selected period.");
  connection("Updating", "", "");
  refresh();
});
byId("harness").addEventListener("change", () => {
  state.harness = byId("harness").value;
  state.agent = "";
  resetPages();
  render();
});
byId("agent").addEventListener("change", () => { state.agent = byId("agent").value; resetPages(); render(); });
byId("reset").addEventListener("click", () => { state.harness = ""; state.agent = ""; resetPages(); render(); });
byId("refresh").addEventListener("click", () => {
  if (preview?.key) fetchPreview(preview);
  connection("Updating", "", ""); refresh();
});
for (const nav of byId("navigation").querySelectorAll("button")) {
  nav.addEventListener("click", () => { state.view = nav.dataset.view; render(); });
}
document.addEventListener("visibilitychange", () => { if (!document.hidden && !request) refresh(); });
refresh();
