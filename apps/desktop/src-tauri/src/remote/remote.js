const form = document.querySelector("#ask");
const question = document.querySelector("#question");
const status = document.querySelector("#status");
const submit = document.querySelector("#submit");
const stop = document.querySelector("#stop");
const result = document.querySelector("#result");
const answer = document.querySelector("#answer");
const evidence = document.querySelector("#evidence");
const coverage = document.querySelector("#coverage");
const sources = document.querySelector("#sources");
let current;

function showSources(event) {
  sources.replaceChildren();
  event.archive_sources.forEach((source, index) => {
    const item = document.createElement("li");
    item.id = `source-${index + 1}`;
    const title = document.createElement("strong");
    title.textContent = source.title;
    const location = document.createElement("div");
    location.className = "location";
    location.textContent = source.location;
    const excerpt = document.createElement("p");
    excerpt.className = "excerpt";
    excerpt.textContent = source.excerpt;
    item.append(title, location, excerpt);
    sources.append(item);
  });
  const notes = [];
  if (event.archive_semantic_unavailable) notes.push("Semantic search was unavailable.");
  if (event.archive_semantic_passages < event.archive_total_passages && event.archive_semantic_passages !== null) {
    notes.push(`Semantic search covered ${event.archive_semantic_passages} of ${event.archive_total_passages} passages.`);
  }
  if (event.archive_incomplete) notes.push(`${event.archive_incomplete} archive items were only partly searchable.`);
  coverage.textContent = notes.join(" ");
  evidence.hidden = sources.children.length === 0 && notes.length === 0;
}

function linkCitations() {
  const text = answer.textContent;
  const parts = text.split(/(\[\d{1,2}\])/g);
  answer.replaceChildren();
  for (const part of parts) {
    const match = /^\[(\d{1,2})\]$/.exec(part);
    const destination = match && document.getElementById(`source-${Number(match[1])}`);
    if (destination) {
      const link = document.createElement("a");
      link.href = `#${destination.id}`;
      link.textContent = part;
      answer.append(link);
    } else {
      answer.append(part);
    }
  }
}

function resetResult() {
  result.hidden = true;
  evidence.hidden = true;
  answer.replaceChildren();
  sources.replaceChildren();
  coverage.textContent = "";
}

function showBusy(busy) {
  submit.disabled = busy;
  stop.hidden = !busy;
}

stop.addEventListener("click", () => current?.abort());
window.addEventListener("pagehide", () => {
  current?.abort();
  current = undefined;
  question.value = "";
  status.textContent = "";
  resetResult();
  showBusy(false);
});

form.addEventListener("submit", async (submitEvent) => {
  submitEvent.preventDefault();
  if (current) return;
  const text = question.value.trim();
  if (!text || new TextEncoder().encode(text).length > 3000) {
    status.textContent = "Enter a question of up to 3,000 bytes.";
    return;
  }
  resetResult();
  showBusy(true);
  status.textContent = "Connecting to your Mac…";
  const controller = new AbortController();
  current = controller;
  try {
    const response = await fetch("/api/ask", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ question: text }),
      cache: "no-store",
      signal: controller.signal,
    });
    if (!response.ok) {
      const problem = await response.json().catch(() => ({}));
      throw new Error(problem.error || "The Mac is unavailable. Check Tailscale and try again.");
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let pending = "";
    let complete = false;
    for (;;) {
      const { value, done } = await reader.read();
      if (current !== controller || done) break;
      pending += decoder.decode(value, { stream: true });
      const lines = pending.split("\n");
      pending = lines.pop();
      for (const line of lines) {
        if (!line) continue;
        const event = JSON.parse(line);
        if (event.error) throw new Error(event.error);
        if (event.archive_progress) status.textContent = event.archive_progress;
        if (event.archive_sources) showSources(event);
        const delta = event.choices?.[0]?.delta?.content;
        if (delta) {
          answer.append(delta);
          result.hidden = false;
        }
        if (event.done) complete = true;
      }
    }
    if (current !== controller) return;
    if (!complete) throw new Error("The connection ended before the answer finished.");
    linkCitations();
    status.textContent = "";
  } catch (error) {
    if (current === controller) {
      if (answer.textContent) linkCitations();
      status.textContent = controller.signal.aborted ? "Stopped. Any partial answer is incomplete." : error.message;
      controller.abort();
    }
  } finally {
    if (current === controller) {
      current = undefined;
      showBusy(false);
    }
  }
});
