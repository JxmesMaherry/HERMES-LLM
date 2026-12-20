import { useEffect, useState } from "react";
import { ArchiveTranscript } from "./ArchiveConversations";
import { bridge, errorText } from "./bridge";
import { Button } from "./components";
import type { Controls } from "./Setup";
import type {
  ArchiveConversation,
  ArchiveMemory,
  ArchiveMemoryPage,
  MemoryDraft,
  MemorySource,
} from "./types";

const PAGE_SIZE = 20;

export default function ArchiveMemories({
  busy,
  run,
  pendingSource,
  refreshToken = 0,
  clearSource,
  onChange,
}: Pick<Controls, "busy" | "run"> & {
  pendingSource: MemorySource | null;
  refreshToken?: number;
  clearSource: () => void;
  onChange: () => void;
}) {
  const [results, setResults] = useState<ArchiveMemoryPage | null>(null);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [error, setError] = useState("");
  const [selected, setSelected] = useState<ArchiveMemory | null>(null);
  const [editor, setEditor] = useState<"create" | "edit" | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [transcript, setTranscript] = useState<ArchiveConversation | null>(
    null,
  );

  useEffect(() => {
    let active = true;
    void bridge.archiveMemories("", 0).then(
      (value) => {
        if (active) {
          setResults(value);
          setQuery("");
          setSearch("");
          setPage(0);
        }
      },
      (error: unknown) => {
        if (active) setError(errorText(error));
      },
    );
    return () => {
      active = false;
    };
  }, [refreshToken]);

  async function loadResults(nextQuery: string, nextPage: number) {
    setResults(await bridge.archiveMemories(nextQuery, nextPage));
    setQuery(nextQuery);
    setPage(nextPage);
    setError("");
  }

  function closeDetails() {
    setSelected(null);
    setConfirmDelete(false);
    setTranscript(null);
  }

  function closeEditor() {
    clearSource();
    setEditor(null);
  }

  async function save(draft: MemoryDraft) {
    const id = await bridge.saveArchiveMemory(draft);
    closeEditor();
    closeDetails();
    onChange();
    setSearch("");
    await loadResults("", 0);
    setSelected(await bridge.archiveMemory(id));
  }

  const editing = pendingSource ? null : editor === "edit" ? selected : null;
  const showEditor = !!pendingSource || editor !== null;
  const latest = selected?.revisions.at(-1);
  return (
    <section className="panel archive-documents">
      <div className="section-heading">
        <h2>Saved memories</h2>
      </div>
      <p>
        Keep a note or preference you want to remember. Memories are saved in
        this archive.
      </p>
      {error && <p role="alert">{error}</p>}
      {showEditor ? (
        <MemoryEditor
          key={pendingSource?.snapshot_id ?? editing?.id ?? "new-memory"}
          memory={editing}
          source={pendingSource}
          busy={busy}
          cancel={closeEditor}
          save={(draft) => void run("Saving memory…", () => save(draft))}
        />
      ) : selected && latest ? (
        <article className="archive-transcript" aria-label="Saved memory">
          <h3>{latest.title}</h3>
          <p className="archive-memory-text">{latest.text}</p>
          <p className="hint">Updated {date(latest.saved_at)}</p>
          {selected.source && (
            <div className="button-row">
              <span>Source · {selected.source.title}</span>
              <Button
                secondary
                disabled={!!busy}
                onClick={() =>
                  void run("Opening memory source…", async () => {
                    if (selected.source) {
                      setTranscript(
                        await bridge.archiveConversation(
                          selected.source.snapshot_id,
                        ),
                      );
                    }
                  })
                }
              >
                View source conversation
              </Button>
            </div>
          )}
          {selected.revisions.length > 1 && (
            <details>
              <summary>
                {selected.revisions.length - 1} earlier revisions
              </summary>
              {selected.revisions
                .slice(0, -1)
                .reverse()
                .map((revision, index) => (
                  <section key={index}>
                    <h4>
                      {revision.title} · {date(revision.saved_at)}
                    </h4>
                    <p className="archive-memory-text">{revision.text}</p>
                  </section>
                ))}
            </details>
          )}
          <div className="button-row">
            <Button disabled={!!busy} onClick={() => setEditor("edit")}>
              Edit memory
            </Button>
            <Button
              secondary
              disabled={!!busy}
              onClick={() => setConfirmDelete(true)}
            >
              Delete memory
            </Button>
            <Button secondary disabled={!!busy} onClick={closeDetails}>
              Back to memories
            </Button>
          </div>
          {confirmDelete && (
            <div className="warning">
              <p>
                Delete this memory and its earlier revisions from this archive?
                Copies may still exist in backups.
              </p>
              <div className="button-row">
                <Button
                  disabled={!!busy}
                  onClick={() =>
                    void run("Deleting memory…", async () => {
                      await bridge.deleteArchiveMemory(
                        selected.id,
                        selected.revisions.length,
                      );
                      closeDetails();
                      onChange();
                      await loadResults(query, 0);
                    })
                  }
                >
                  Confirm delete memory
                </Button>
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => setConfirmDelete(false)}
                >
                  Cancel deletion
                </Button>
              </div>
            </div>
          )}
          {transcript && (
            <ArchiveTranscript
              conversation={transcript}
              busy={busy}
              close={() => setTranscript(null)}
            />
          )}
        </article>
      ) : (
        <>
          <div className="button-row">
            <Button disabled={!!busy} onClick={() => setEditor("create")}>
              New memory
            </Button>
          </div>
          <form
            className="form-row"
            onSubmit={(event) => {
              event.preventDefault();
              void run("Searching memories…", () => loadResults(search, 0));
            }}
          >
            <label>
              Search saved memories
              <input
                type="search"
                maxLength={160}
                value={search}
                onChange={(event) => setSearch(event.target.value)}
              />
            </label>
            <Button secondary type="submit" disabled={!!busy}>
              Search memories
            </Button>
          </form>
          {results?.total === 0 && (
            <p>
              {query
                ? "No memories match this search."
                : "Your saved memories will appear here."}
            </p>
          )}
          {!!results?.total && (
            <>
              <ul className="archive-conversation-list">
                {results.entries.map((entry) => (
                  <li key={entry.id}>
                    <button
                      type="button"
                      disabled={!!busy}
                      onClick={() =>
                        void run("Opening memory…", async () => {
                          setSelected(await bridge.archiveMemory(entry.id));
                        })
                      }
                    >
                      {entry.title}
                    </button>
                    <span>
                      {date(entry.saved_at)} · {entry.revisions}{" "}
                      {entry.revisions === 1 ? "version" : "versions"}
                    </span>
                  </li>
                ))}
              </ul>
              {results.total > PAGE_SIZE && (
                <div className="button-row">
                  <Button
                    secondary
                    disabled={!!busy || page === 0}
                    onClick={() =>
                      void run("Loading memories…", () =>
                        loadResults(query, page - 1),
                      )
                    }
                  >
                    Previous memories
                  </Button>
                  <span>
                    Page {page + 1} of {Math.ceil(results.total / PAGE_SIZE)}
                  </span>
                  <Button
                    secondary
                    disabled={!!busy || (page + 1) * PAGE_SIZE >= results.total}
                    onClick={() =>
                      void run("Loading memories…", () =>
                        loadResults(query, page + 1),
                      )
                    }
                  >
                    Next memories
                  </Button>
                </div>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}

function MemoryEditor({
  memory,
  source,
  busy,
  save,
  cancel,
}: {
  memory: ArchiveMemory | null;
  source: MemorySource | null;
  busy: string;
  save: (draft: MemoryDraft) => void;
  cancel: () => void;
}) {
  const latest = memory?.revisions.at(-1);
  const [title, setTitle] = useState(latest?.title ?? "");
  const [text, setText] = useState(latest?.text ?? "");
  return (
    <form
      className="archive-memory-editor"
      onSubmit={(event) => {
        event.preventDefault();
        if (!title.trim() || !text.trim()) return;
        save(
          memory
            ? {
                mode: "edit",
                id: memory.id,
                expected_revision: memory.revisions.length,
                title,
                text,
              }
            : {
                mode: "create",
                source_id: source?.snapshot_id ?? null,
                title,
                text,
              },
        );
      }}
    >
      <h3>{memory ? "Edit memory" : "New memory"}</h3>
      {source && <p>Source · {source.title}</p>}
      <label>
        Memory title
        <input
          autoFocus
          required
          disabled={!!busy}
          maxLength={160}
          value={title}
          onChange={(event) => setTitle(event.target.value)}
        />
      </label>
      <label>
        Memory text
        <textarea
          required
          rows={4}
          disabled={!!busy}
          maxLength={8000}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <div className="button-row">
        <Button
          type="submit"
          disabled={!!busy || !title.trim() || !text.trim()}
        >
          Save memory
        </Button>
        <Button secondary disabled={!!busy} onClick={cancel}>
          Cancel
        </Button>
      </div>
    </form>
  );
}

function date(seconds: number) {
  return new Date(seconds * 1000).toLocaleString();
}
