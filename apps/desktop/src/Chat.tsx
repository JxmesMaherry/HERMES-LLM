import { useEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  ArrowUp,
  BookOpen,
  MessageSquarePlus,
  Square,
  Trash2,
  Sparkles,
} from "lucide-react";
import { bridge, errorText } from "./bridge";
import { Button } from "./components";
import type {
  ArchiveCitation,
  ArchiveSourceRef,
  ArchiveSourceView,
  Config,
  Conversation,
  Model,
  Message,
  StreamEvent,
  SharingDraft,
} from "./types";
const EMBEDDING_MODEL = "nomic-embed-text:v1.5";

export default function Chat({
  config,
  models,
  connected,
  ollamaOnline = connected,
  refreshModels,
  report,
  onReviewSharing,
}: {
  config: Config;
  models: Model[];
  connected: boolean;
  ollamaOnline?: boolean;
  refreshModels?: () => Promise<void>;
  report: (error: string) => void;
  onReviewSharing?: (draft: SharingDraft) => void;
}) {
  const [history, setHistory] = useState<Conversation[]>([]);
  const [active, setActive] = useState<string | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [model, setModel] = useState(config.model);
  const [input, setInput] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [useKnowledge, setUseKnowledge] = useState(false);
  const [sources, setSources] = useState<string[]>([]);
  const [useArchive, setUseArchive] = useState(false);
  const [archiveProgress, setArchiveProgress] = useState("");
  const [installingSearch, setInstallingSearch] = useState(false);
  const [searchInstalled, setSearchInstalled] = useState(false);
  const hasSemantic =
    searchInstalled || models.some((item) => item.name === EMBEDDING_MODEL);
  const chatModels = models.filter(
    (item) => !item.name.startsWith("nomic-embed-text:"),
  );
  const [archiveResults, setArchiveResults] = useState<
    Record<
      number,
      {
        citations: ArchiveCitation[];
        incomplete: number;
        semanticPassages: number | null;
        totalPassages: number;
        semanticUnavailable: boolean;
      }
    >
  >({});
  const [sourceView, setSourceView] = useState<{
    source: ArchiveSourceRef;
    turn: number;
    view: ArchiveSourceView;
  } | null>(null);
  const [sourceBusy, setSourceBusy] = useState(false);
  const request = useRef<string | null>(null);
  const canChat = useArchive ? ollamaOnline : connected;
  const bottom = useRef<HTMLDivElement>(null);
  const loaded = useRef(false);
  useEffect(() => {
    void bridge
      .history()
      .then((chats) => {
        setHistory(chats);
        loaded.current = true;
      })
      .catch((e) => report(errorText(e)));
  }, [report]);
  useEffect(() => {
    bottom.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages]);
  const persist = async (next: Conversation[]) => {
    await bridge.saveHistory(next);
    setHistory(next);
  };
  async function send() {
    if (
      !input.trim() ||
      streaming ||
      sourceBusy ||
      installingSearch ||
      !canChat ||
      (!useArchive && !loaded.current)
    )
      return;
    if (!chatModels.some((candidate) => candidate.name === model)) return;
    const id = active ?? crypto.randomUUID();
    const prompt = input.trim();
    if (useArchive && new TextEncoder().encode(prompt).length > 3000) {
      report("Shorten the archive question to 3,000 bytes.");
      return;
    }
    const next: Message[] = [...messages, { role: "user", content: prompt }];
    const assistantIndex = next.length;
    setActive(id);
    setInput("");
    setMessages([...next, { role: "assistant", content: "" }]);
    setStreaming(true);
    setArchiveProgress("");
    setSources([]);
    setSourceView(null);
    const requestId = crypto.randomUUID();
    request.current = requestId;
    let answer = "";
    const saveTurn = (turns: Message[]) =>
      persist([
        {
          id,
          title: turns[0].content.slice(0, 64),
          messages: turns,
          model,
          updated: Date.now(),
        },
        ...history.filter((c) => c.id !== id),
      ]);
    const update = (event: StreamEvent) => {
      if (event.archive_progress) setArchiveProgress(event.archive_progress);
      const text = event.choices?.[0]?.delta?.content;
      if (text) {
        answer += text;
        setMessages([...next, { role: "assistant", content: answer }]);
      }
      if (event.sources) {
        setSources(
          event.sources.map(
            (s) =>
              s.source?.name ?? s.metadata?.[0]?.name ?? "Indexed document",
          ),
        );
      }
      if (event.archive_sources) {
        const citations = event.archive_sources;
        setArchiveResults((old) => ({
          ...old,
          [assistantIndex]: {
            citations,
            incomplete: event.archive_incomplete ?? 0,
            semanticPassages: event.archive_semantic_passages ?? null,
            totalPassages: event.archive_total_passages ?? 0,
            semanticUnavailable: event.archive_semantic_unavailable ?? false,
          },
        }));
      }
    };
    try {
      // Archive passages and the answers that quote them stay in this session.
      if (useArchive) {
        await bridge.askArchive(requestId, model, prompt, hasSemantic, update);
      } else {
        await saveTurn(next);
        await bridge.chat(requestId, model, next, useKnowledge, update);
      }
      if (!answer)
        report(
          "The local model returned no answer text. Check Ollama and retry.",
        );
    } catch (error) {
      report(errorText(error));
    } finally {
      const completed: Message[] = answer
        ? [...next, { role: "assistant", content: answer }]
        : next;
      if (useArchive && !answer) {
        setArchiveResults((old) => {
          const nextResults = { ...old };
          delete nextResults[assistantIndex];
          return nextResults;
        });
      }
      if (!useArchive) {
        try {
          await saveTurn(completed);
        } catch (error) {
          report(errorText(error));
        }
      }
      setMessages(completed);
      setStreaming(false);
      setArchiveProgress("");
      request.current = null;
    }
  }

  function newChat() {
    setActive(null);
    setMessages([]);
    setSources([]);
    setArchiveResults({});
    setSourceView(null);
    setInput("");
    setModel(config.model);
  }

  async function installSemanticSearch() {
    setInstallingSearch(true);
    try {
      await bridge.pull(EMBEDDING_MODEL, () => {});
      setSearchInstalled(true);
      await refreshModels?.();
    } catch (error) {
      report(errorText(error));
    } finally {
      setInstallingSearch(false);
    }
  }

  async function viewSource(citation: ArchiveCitation, turn: number) {
    setSourceBusy(true);
    setSourceView(null);
    try {
      setSourceView({
        turn,
        source: citation.source,
        view: await bridge.archiveSource(citation.source),
      });
    } catch (error) {
      report(errorText(error));
    } finally {
      setSourceBusy(false);
    }
  }

  return (
    <div className="chat-layout">
      <aside className="chat-history">
        <Button secondary disabled={streaming || sourceBusy} onClick={newChat}>
          <MessageSquarePlus size={16} />
          New conversation
        </Button>
        <p className="eyebrow">ON THIS MAC</p>
        {history.length === 0 && (
          <p className="hint">Your conversations will appear here.</p>
        )}
        {history.map((c) => (
          <div
            key={c.id}
            className={`history-item ${active === c.id ? "selected" : ""}`}
          >
            <button
              disabled={streaming || sourceBusy}
              onClick={() => {
                newChat();
                setUseArchive(false);
                setActive(c.id);
                setMessages(c.messages);
                setModel(c.model);
                setSources([]);
              }}
            >
              {c.title}
            </button>
            <button
              aria-label={`Delete ${c.title}`}
              disabled={streaming || sourceBusy}
              onClick={() =>
                void persist(history.filter((h) => h.id !== c.id))
                  .then(() => {
                    if (active === c.id) newChat();
                  })
                  .catch((e) => report(errorText(e)))
              }
            >
              <Trash2 size={13} />
            </button>
          </div>
        ))}
        <p className="history-note">
          {useArchive
            ? "SSD archive answers and citations stay in this session."
            : "Desktop history is stored locally. Open WebUI has its own browser history."}
        </p>
      </aside>
      <section className="chat-main">
        <header className="chat-toolbar">
          <div>
            <span className="eyebrow">PRIVATE CONVERSATION</span>
            <select
              aria-label="Chat model"
              value={chatModels.some((m) => m.name === model) ? model : ""}
              disabled={streaming}
              onChange={(e) => setModel(e.target.value)}
            >
              <option value="" disabled>
                Select an installed model
              </option>
              {chatModels.map((m) => (
                <option key={m.name}>{m.name}</option>
              ))}
            </select>
          </div>
          <div className="chat-retrieval-options">
            <label
              className={`knowledge-toggle ${!useArchive && useKnowledge ? "enabled" : ""}`}
            >
              <BookOpen size={16} />
              <input
                type="checkbox"
                checked={!useArchive && useKnowledge}
                disabled={useArchive || !config.knowledge_id || streaming}
                onChange={(e) => setUseKnowledge(e.target.checked)}
              />
              Use knowledge base
            </label>
            <label
              className={`knowledge-toggle ${useArchive ? "enabled" : ""}`}
            >
              <BookOpen size={16} />
              <input
                type="checkbox"
                checked={useArchive}
                disabled={streaming || sourceBusy}
                onChange={(event) => {
                  setUseArchive(event.target.checked);
                  if (messages.length > 0) newChat();
                }}
              />
              Use SSD archive
            </label>
            {useArchive && !hasSemantic && (
              <Button
                secondary
                disabled={!ollamaOnline || streaming || installingSearch}
                onClick={() => void installSemanticSearch()}
              >
                {installingSearch
                  ? "Downloading search model…"
                  : "Enable semantic search"}
              </Button>
            )}
          </div>
        </header>
        <div className="messages">
          {!messages.length && (
            <div className="chat-welcome">
              <div className="orb">
                <Sparkles size={34} />
              </div>
              <p className="eyebrow">A SPACE TO THINK</p>
              <h1>
                {useArchive ? "Ask your SSD archive" : "What’s on your mind?"}
              </h1>
              <p>
                {useArchive
                  ? "Ask about original documents, imported conversations and saved memories."
                  : "Explore an idea, work through a problem, or find an answer in your documents."}
              </p>
              {!useArchive && (
                <div className="suggestions">
                  {[
                    "Help me think through an idea",
                    "Summarise what you know about…",
                    "Find a fact in my documents",
                  ].map((s) => (
                    <button
                      key={s}
                      onClick={() => {
                        setInput(s);
                        if (s.startsWith("Find") && config.knowledge_id)
                          setUseKnowledge(true);
                      }}
                    >
                      {s}
                      <ArrowUp size={13} />
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
          {messages.map((m, i) => (
            <article key={i} className={`message ${m.role}`}>
              <div className="message-role">
                {m.role === "user" ? "YOU" : "Anamnesis"}
                {m.role === "assistant" && <span>LOCAL AI</span>}
              </div>
              <div className="prose">
                <ReactMarkdown
                  remarkPlugins={[remarkGfm]}
                  skipHtml
                  components={{
                    img: () => <em>[Image omitted for privacy]</em>,
                    a: ({ children }) => (
                      <span className="rendered-link">{children}</span>
                    ),
                  }}
                >
                  {m.content ||
                    (streaming ? archiveProgress || "Thinking…" : "")}
                </ReactMarkdown>
              </div>
              {m.role === "assistant" && archiveResults[i] && (
                <div className="sources archive-citations">
                  {archiveResults[i].citations.length > 0 && (
                    <>
                      <strong>Retrieved archive sources</strong>
                      <ol>
                        {archiveResults[i].citations.map((citation, index) => (
                          <li key={index}>
                            <button
                              type="button"
                              className="text-button"
                              disabled={sourceBusy}
                              onClick={() => void viewSource(citation, i)}
                            >
                              [{index + 1}] {citation.title} ·{" "}
                              {citation.location}
                            </button>
                          </li>
                        ))}
                      </ol>
                    </>
                  )}
                  {archiveResults[i].semanticUnavailable && (
                    <p role="status">
                      Semantic search was unavailable. This answer used keyword
                      matches.
                    </p>
                  )}
                  {archiveResults[i].semanticPassages !== null &&
                    archiveResults[i].semanticPassages <
                      archiveResults[i].totalPassages && (
                      <p role="status">
                        Semantic search covered{" "}
                        {archiveResults[i].semanticPassages.toLocaleString()} of{" "}
                        {archiveResults[i].totalPassages.toLocaleString()}{" "}
                        indexed passages. Keyword search covered the full index.
                      </p>
                    )}
                  {archiveResults[i].incomplete > 0 && (
                    <p role="status">
                      {archiveResults[i].incomplete} archive items were only
                      partly searchable or could not be indexed.
                    </p>
                  )}
                  {sourceView?.turn === i && (
                    <section
                      className="archive-transcript"
                      aria-label="Archive source passage"
                    >
                      <h3>{sourceView.view.title}</h3>
                      <p>{sourceView.view.location}</p>
                      <p className="archive-memory-text">
                        {sourceView.view.text}
                      </p>
                      <div className="button-row">
                        {sourceView.view.can_open_original && (
                          <Button
                            secondary
                            onClick={() =>
                              void bridge
                                .openArchiveOriginal(sourceView.source)
                                .catch((error) => report(errorText(error)))
                            }
                          >
                            Open original document
                          </Button>
                        )}
                        {onReviewSharing && (
                          <Button
                            secondary
                            disabled={streaming}
                            onClick={() =>
                              onReviewSharing({
                                archiveId: sourceView.source.archive_id,
                                title: sourceView.view.title,
                                text: sourceView.view.text,
                              })
                            }
                          >
                            Review passage for sharing
                          </Button>
                        )}
                        <Button secondary onClick={() => setSourceView(null)}>
                          Close source
                        </Button>
                      </div>
                    </section>
                  )}
                </div>
              )}
            </article>
          ))}
          {sources.length > 0 && (
            <div className="sources">
              <BookOpen size={14} /> Retrieved sources:{" "}
              {[...new Set(sources)].join(", ")}
            </div>
          )}
          <div ref={bottom} />
        </div>
        <form
          className="composer"
          onSubmit={(e) => {
            e.preventDefault();
            void send();
          }}
        >
          <textarea
            aria-label="Message"
            placeholder={
              useArchive
                ? canChat
                  ? "Ask a question about your SSD archive."
                  : "Start Ollama to ask your archive."
                : canChat
                  ? "Ask anything. It stays on this Mac."
                  : "Start the backend and sign in to chat."
            }
            value={input}
            onChange={(e) => setInput(e.target.value)}
            rows={3}
            maxLength={useArchive ? 3000 : 200_000}
            disabled={streaming}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void send();
              }
            }}
          />
          <div className="composer-footer">
            <span>
              <i className="local-dot" />
              Local inference
              {useArchive
                ? hasSemantic
                  ? " · Hybrid archive search"
                  : " · Keyword archive search"
                : useKnowledge
                  ? " · Knowledge retrieval enabled"
                  : ""}
            </span>
            {streaming ? (
              <button
                aria-label="Cancel response"
                className="send"
                type="button"
                onClick={() => {
                  if (request.current)
                    void bridge
                      .cancel(request.current)
                      .catch((e) => report(errorText(e)));
                }}
              >
                <Square size={16} />
              </button>
            ) : (
              <button
                className="send"
                aria-label="Send message"
                disabled={
                  !canChat ||
                  sourceBusy ||
                  installingSearch ||
                  !input.trim() ||
                  !chatModels.some((m) => m.name === model)
                }
              >
                <ArrowUp size={19} />
              </button>
            )}
          </div>
        </form>
        <p className="chat-disclaimer">
          AI can make mistakes. Check important answers against the original
          sources.
        </p>
      </section>
    </div>
  );
}
