const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const input = document.querySelector("#search");
const resultsElement = document.querySelector("#results");
const resultList = document.querySelector("#result-list");
const statusElement = document.querySelector("#status");
const filterButtons = [...document.querySelectorAll(".filter-button")];
let commands = [];
let notes = [];
let results = [];
let selectedIndex = 0;
let selectedFilter = null;
let currentHeight = 80;
let statusTimer;

function evaluateMath(source) {
  let position = 0;
  const text = source.replace(/\s+/g, "");

  function parseExpression() {
    let value = parseTerm();
    while (text[position] === "+" || text[position] === "-") {
      const operator = text[position++];
      const right = parseTerm();
      value = operator === "+" ? value + right : value - right;
    }
    return value;
  }

  function parseTerm() {
    let value = parseUnary();
    while (text[position] === "*" || text[position] === "/" || text[position] === "%") {
      const operator = text[position++];
      const right = parseUnary();
      if ((operator === "/" || operator === "%") && right === 0) {
        throw new Error("Cannot divide by zero");
      }
      if (operator === "*") value *= right;
      if (operator === "/") value /= right;
      if (operator === "%") value %= right;
    }
    return value;
  }

  function parseUnary() {
    if (text[position] === "+") {
      position += 1;
      return parseUnary();
    }
    if (text[position] === "-") {
      position += 1;
      return -parseUnary();
    }
    return parsePrimary();
  }

  function parsePrimary() {
    if (text[position] === "(") {
      position += 1;
      const value = parseExpression();
      if (text[position++] !== ")") throw new Error("Missing closing parenthesis");
      return value;
    }
    const match = text.slice(position).match(/^(?:\d+(?:\.\d*)?|\.\d+)/);
    if (!match) throw new Error("Expected a number");
    position += match[0].length;
    return Number(match[0]);
  }

  if (!text || !/[+\-*/%()]/.test(text)) return null;
  try {
    const value = parseExpression();
    if (position !== text.length || !Number.isFinite(value)) return null;
    return value;
  } catch {
    return null;
  }
}

function makeAction(name, description, action) {
  return { name, description, action, isAction: true };
}

function belongsToFilter(result, filter) {
  if (!filter) return true;
  if (filter === "apps") return ["app", "exe", "vscode"].includes(result.type);
  if (filter === "folders") return result.type === "folder";
  if (filter === "notes") {
    return result.type === "note" || result.action === "note" || result.action === "math";
  }
  return (
    result.type === "url" ||
    result.type === "shell" ||
    result.type === "builtin" ||
    result.action === "reload"
  );
}

function getResults(query) {
  const normalized = query.trim();
  const lower = normalized.toLocaleLowerCase();
  let candidates = [...commands, ...notes];

  if (lower === "reload") {
    candidates = [makeAction("Reload commands", "Re-index apps and reload commands", "reload")];
  } else if (lower.startsWith("note ")) {
    const text = normalized.slice(5).trim();
    candidates = text ? [makeAction("Save note", text, "note")] : [];
  } else if (normalized.startsWith("=")) {
    const value = evaluateMath(normalized.slice(1));
    candidates =
      value === null
        ? []
        : [makeAction(`= ${value}`, "Copy result to clipboard", "math")];
  } else {
    const value = evaluateMath(normalized);
    if (value !== null) {
      candidates = [makeAction(`= ${value}`, "Copy result to clipboard", "math")];
    }
  }

  if (!lower && !selectedFilter) return [];
  return candidates
    .filter((result) => belongsToFilter(result, selectedFilter))
    .filter((result) => {
      if (!lower) return true;
      const searchable = [
        result.name,
        result.description,
        result.type,
        result.target,
        result.action,
      ]
        .filter(Boolean)
        .join(" ")
        .toLocaleLowerCase();
      return searchable.includes(lower);
    })
    .sort((left, right) => {
      if (!lower) return left.name.localeCompare(right.name);
      const leftName = left.name.toLocaleLowerCase();
      const rightName = right.name.toLocaleLowerCase();
      const leftStarts = leftName.startsWith(lower) ? 0 : 1;
      const rightStarts = rightName.startsWith(lower) ? 0 : 1;
      return leftStarts - rightStarts || leftName.localeCompare(rightName);
    })
    .slice(0, 7);
}

function resizeWindow(height) {
  if (height === currentHeight) return;
  currentHeight = height;
  invoke("set_window_height", { height }).catch((error) => {
    statusElement.textContent = `Resize failed: ${String(error)}`;
  });
}

function render() {
  results = getResults(input.value);
  selectedIndex = Math.min(selectedIndex, Math.max(0, results.length - 1));
  resultList.replaceChildren();

  if (results.length) {
    results.forEach((result, index) => {
      const row = document.createElement("button");
      row.type = "button";
      row.className = `result${index === selectedIndex ? " selected" : ""}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", String(index === selectedIndex));

      const mark = document.createElement("span");
      mark.className = "result-mark";
      if (result.icon && isAppResult(result)) {
        const icon = document.createElement("img");
        icon.className = "result-icon";
        icon.src = result.icon;
        icon.alt = "";
        mark.append(icon);
      } else {
        mark.append(createResultIcon(result));
      }

      const copy = document.createElement("span");
      copy.className = "result-copy";
      const title = document.createElement("span");
      title.className = "result-title";
      title.textContent = result.name;
      const description = document.createElement("span");
      description.className = "result-description";
      description.textContent = result.description || result.target || "";
      copy.append(title, description);

      const detail = document.createElement("span");
      detail.className = "result-detail";
      detail.textContent = result.detail || result.type?.toUpperCase() || "";

      row.append(mark, copy, detail);
      row.addEventListener("mouseenter", () => selectResult(index));
      row.addEventListener("click", () => runSelected(index));
      resultList.append(row);
    });
  } else if (input.value.trim() || selectedFilter) {
    const empty = document.createElement("div");
    empty.className = "empty-result";
    empty.textContent = "No matching results";
    resultList.append(empty);
  }

  filterButtons.forEach((button) => {
    button.setAttribute(
      "aria-pressed",
      String(button.dataset.filter === selectedFilter),
    );
  });
  const expanded = Boolean(input.value.trim() || selectedFilter || statusElement.textContent);
  resultsElement.classList.toggle("has-results", expanded);
  const visibleRows = Math.max(1, results.length);
  const height = expanded
    ? Math.min(464, 117 + visibleRows * 45 + (statusElement.textContent ? 20 : 0))
    : 88;
  resizeWindow(height);
}

function selectResult(index) {
  selectedIndex = index;
  resultList.querySelectorAll(".result").forEach((item, itemIndex) => {
    item.classList.toggle("selected", itemIndex === selectedIndex);
    item.setAttribute("aria-selected", String(itemIndex === selectedIndex));
  });
}

function isAppResult(result) {
  return ["app", "exe", "vscode"].includes(result.type);
}

function createResultIcon(result) {
  const type = result.isAction
    ? result.action === "math" || result.action === "note"
      ? "note"
      : "reload"
    : result.type === "builtin"
      ? result.target
      : result.type || "app";
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.classList.add("result-svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const shapes = {
    app: [["rect", "x", "4", "y", "4", "width", "16", "height", "16", "rx", "3"], ["path", "d", "M9 10h6M9 14h6"]],
    exe: [["rect", "x", "4", "y", "4", "width", "16", "height", "16", "rx", "3"], ["path", "d", "M9 10h6M9 14h6"]],
    vscode: [["rect", "x", "4", "y", "4", "width", "16", "height", "16", "rx", "3"], ["path", "d", "M9 10h6M9 14h6"]],
    folder: [["path", "d", "M3.5 7.5A2.5 2.5 0 0 1 6 5h4l2 2h6a2.5 2.5 0 0 1 2.5 2.5v7A2.5 2.5 0 0 1 18 19H6a2.5 2.5 0 0 1-2.5-2.5z"]],
    shell: [["path", "d", "m8 7-5 5 5 5M16 7l5 5-5 5M14 4l-4 16"]],
    url: [["path", "d", "M10 13a5 5 0 0 0 7.07 0l2-2A5 5 0 0 0 12 3.93l-1.14 1.14"], ["path", "d", "M14 11a5 5 0 0 0-7.07 0l-2 2A5 5 0 0 0 12 20.07l1.14-1.14"]],
    note: [["rect", "x", "5", "y", "4", "width", "14", "height", "17", "rx", "2.5"], ["path", "d", "M8.5 10h7M8.5 14h7M8.5 18h4"]],
    reload: [["path", "d", "M20 7v5h-5M4 17v-5h5"], ["path", "d", "M5.5 9A7 7 0 0 1 17 6l3 6M4 12l3 6a7 7 0 0 0 11.5-3"]],
    builtin: [["rect", "x", "5", "y", "10", "width", "14", "height", "11", "rx", "2"], ["path", "d", "M8 10V7a4 4 0 0 1 8 0v3M12 14v3"]],
    lock: [["rect", "x", "5", "y", "10", "width", "14", "height", "11", "rx", "2"], ["path", "d", "M8 10V7a4 4 0 0 1 8 0v3M12 14v3"]],
    sleep: [["path", "d", "M20.9 13A9 9 0 0 1 11 3.1 9 9 0 1 0 20.9 13z"]],
    trash: [["path", "d", "M4 7h16M10 11v6M14 11v6M5 7l1 14h12l1-14M9 7V4h6v3"]],
  };
  for (const shape of shapes[type] || shapes.app) {
    const element = document.createElementNS("http://www.w3.org/2000/svg", shape[0]);
    for (let index = 1; index < shape.length; index += 2) {
      element.setAttribute(shape[index], shape[index + 1]);
    }
    svg.append(element);
  }
  return svg;
}

function flashStatus(message) {
  statusElement.textContent = message;
  window.clearTimeout(statusTimer);
  render();
  statusTimer = window.setTimeout(() => {
    statusElement.textContent = "";
    render();
  }, 1400);
}

async function runSelected(index = selectedIndex) {
  const selected = results[index];
  if (!selected) return;
  try {
    if (selected.isAction) {
      if (selected.action === "math") {
        const answer = selected.name.slice(2);
        await navigator.clipboard.writeText(answer);
        flashStatus("Copied");
        return;
      }
      if (selected.action === "note") {
        await invoke("save_note", { text: selected.description });
        await reloadCommands();
        input.value = "";
        flashStatus("Saved");
        return;
      }
      if (selected.action === "reload") {
        await reloadCommands();
        input.value = "";
        flashStatus("Commands reloaded");
        return;
      }
    }
    if (selected.type === "note") {
      await navigator.clipboard.writeText(selected.target);
      flashStatus("Copied note");
      return;
    }
    await invoke("execute_command", { command: selected });
    await invoke("hide_window");
  } catch (error) {
    flashStatus(`Error: ${String(error)}`);
  }
}

async function reloadCommands() {
  [commands, notes] = await Promise.all([
    invoke("load_commands"),
    invoke("load_notes"),
  ]);
  render();
}

input.addEventListener("input", () => {
  selectedIndex = 0;
  render();
});

input.addEventListener("keydown", (event) => {
  if (event.key === "ArrowDown" && results.length) {
    event.preventDefault();
    selectResult((selectedIndex + 1) % results.length);
  } else if (event.key === "ArrowUp" && results.length) {
    event.preventDefault();
    selectResult((selectedIndex - 1 + results.length) % results.length);
  } else if (event.key === "Enter") {
    event.preventDefault();
    runSelected();
  } else if (event.key === "Escape") {
    event.preventDefault();
    invoke("hide_window").catch((error) => flashStatus(`Error: ${String(error)}`));
  }
});

filterButtons.forEach((button) => {
  button.addEventListener("click", () => {
    selectedFilter =
      selectedFilter === button.dataset.filter ? null : button.dataset.filter;
    selectedIndex = 0;
    render();
    input.focus();
  });
});

listen("launcher-focus", () => {
  input.focus();
  input.select();
  statusElement.textContent = "";
  render();
});

reloadCommands().catch((error) => flashStatus(`Error: ${String(error)}`));
render();
