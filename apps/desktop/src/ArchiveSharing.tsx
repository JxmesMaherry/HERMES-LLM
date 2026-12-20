import { useEffect, useState } from "react";
import { bridge, errorText } from "./bridge";
import { Button } from "./components";
import type { Controls } from "./Setup";
import type { MemorySuggestion, SharingDraft, SharingStatus } from "./types";

export default function ArchiveSharing({
  archiveId,
  sourceDraft,
  clearSource,
  busy,
  run,
  onAccept,
}: Pick<Controls, "busy" | "run"> & {
  archiveId: string;
  sourceDraft: SharingDraft | null;
  clearSource: () => void;
  onAccept: () => void;
}) {
  const [status, setStatus] = useState<SharingStatus | null>(null);
  const [error, setError] = useState("");
  const [newCopy, setNewCopy] = useState(false);
  const [review, setReview] = useState<MemorySuggestion | null>(null);
  const [feedback, setFeedback] = useState("");

  useEffect(() => {
    let mounted = true;
    void bridge.archiveSharing(archiveId).then(
      (result) => {
        if (mounted) setStatus(result);
      },
      (problem: unknown) => {
        if (mounted) setError(errorText(problem));
      },
    );
    return () => {
      mounted = false;
    };
  }, [archiveId]);

  async function refresh() {
    setStatus(await bridge.archiveSharing(archiveId));
    setError("");
  }

  function closeCopy() {
    setNewCopy(false);
    clearSource();
  }

  const copyOpen = !!sourceDraft || newCopy;
  return (
    <section className="panel archive-documents">
      <h2>Approved sharing</h2>
      <p>
        Connected assistants can search copies you approve here. Memory
        suggestions wait for your review.
      </p>
      {error && <p role="alert">{error}</p>}
      {feedback && <p role="status">{feedback}</p>}
      {status?.directory && <p className="path">{status.directory}</p>}
      <div className="button-row">
        {status && !status.directory && (
          <Button
            secondary
            disabled={!!busy}
            onClick={() =>
              void run("Preparing MCP sharing…", async () => {
                await bridge.prepareArchiveSharing(archiveId);
                await refresh();
              })
            }
          >
            Prepare MCP sharing
          </Button>
        )}
        {!copyOpen && !review && (
          <Button disabled={!!busy} onClick={() => setNewCopy(true)}>
            Review new copy
          </Button>
        )}
        <Button
          secondary
          disabled={!!busy}
          onClick={() => void run("Checking MCP sharing…", refresh)}
        >
          Refresh sharing
        </Button>
      </div>
      {copyOpen && (
        <ReviewForm
          key={sourceDraft ? JSON.stringify(sourceDraft) : "manual"}
          title="Approve a copy for sharing"
          initialTitle={sourceDraft?.title.slice(0, 160) ?? ""}
          initialText={sourceDraft?.text ?? ""}
          busy={busy}
          approval
          cancel={closeCopy}
          submit={(title, text) =>
            void run("Approving shared copy…", async () => {
              await bridge.approveArchivePassage(archiveId, title, text);
              closeCopy();
              setFeedback(
                "The reviewed copy is now available to connected assistants.",
              );
              await refresh();
            })
          }
        />
      )}
      {status && (
        <>
          <h3>Approved copies</h3>
          {!status.approved.length && (
            <p className="hint">No copies have been approved.</p>
          )}
          {status.approved.map((item) => (
            <details key={item.id}>
              <summary>{item.title}</summary>
              <p className="archive-memory-text">{item.text}</p>
              <Button
                secondary
                disabled={!!busy}
                onClick={() =>
                  void run("Revoking shared copy…", async () => {
                    await bridge.revokeArchivePassage(archiveId, item.id);
                    setFeedback(
                      "This copy is unavailable to future connector requests.",
                    );
                    await refresh();
                  })
                }
              >
                Revoke sharing
              </Button>
            </details>
          ))}
          <h3>Memory review inbox</h3>
          {!status.suggestions.length && (
            <p className="hint">No suggestions are waiting for review.</p>
          )}
          {status.unreadable > 0 && (
            <p role="status">{status.unreadable} unreadable inbox entries.</p>
          )}
          {status.suggestions.map((item) => (
            <div key={item.id} className="button-row">
              <span>
                {item.title} · {item.submitted_by}
              </span>
              <Button
                secondary
                disabled={!!busy || copyOpen}
                onClick={() => setReview(item)}
              >
                Review suggestion
              </Button>
            </div>
          ))}
          {review && (
            <div className="archive-transcript">
              <p>Suggested by {review.submitted_by}</p>
              {review.approved_source_ids.length > 0 && (
                <p>
                  References{" "}
                  {review.approved_source_ids
                    .map(
                      (id) =>
                        status.approved.find((item) => item.id === id)?.title ??
                        "an unavailable approved copy",
                    )
                    .join(", ")}
                  .
                </p>
              )}
              <ReviewForm
                key={review.id}
                title="Review memory suggestion"
                initialTitle={review.title}
                initialText={review.text}
                busy={busy}
                cancel={() => setReview(null)}
                submit={(title, text) =>
                  void run("Saving reviewed memory…", async () => {
                    await bridge.resolveArchiveSuggestion(
                      archiveId,
                      review.id,
                      { action: "accept", title, text },
                    );
                    setReview(null);
                    onAccept();
                    setFeedback("Saved to private memories.");
                    await refresh();
                  })
                }
              />
              <Button
                secondary
                disabled={!!busy}
                onClick={() =>
                  void run("Dismissing suggestion…", async () => {
                    await bridge.resolveArchiveSuggestion(
                      archiveId,
                      review.id,
                      { action: "dismiss" },
                    );
                    setReview(null);
                    setFeedback("Suggestion dismissed.");
                    await refresh();
                  })
                }
              >
                Dismiss suggestion
              </Button>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function ReviewForm({
  title,
  initialTitle,
  initialText,
  busy,
  approval = false,
  cancel,
  submit,
}: {
  title: string;
  initialTitle: string;
  initialText: string;
  busy: string;
  approval?: boolean;
  cancel: () => void;
  submit: (title: string, text: string) => void;
}) {
  const [label, setLabel] = useState(initialTitle);
  const [text, setText] = useState(initialText);
  const [approved, setApproved] = useState(false);
  const valid =
    label.trim().length > 0 &&
    text.trim().length > 0 &&
    (!approval || approved);
  return (
    <form
      className="archive-memory-editor"
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && !busy) submit(label, text);
      }}
    >
      <h3>{title}</h3>
      <label>
        {approval ? "Shared title" : "Memory title"}
        <input
          autoFocus
          maxLength={160}
          required
          disabled={!!busy}
          value={label}
          onChange={(event) => {
            setLabel(event.target.value);
            setApproved(false);
          }}
        />
      </label>
      <label>
        {approval ? "Shared text" : "Memory text"}
        <textarea
          maxLength={4000}
          rows={5}
          required
          disabled={!!busy}
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setApproved(false);
          }}
        />
      </label>
      {approval && (
        <label className="checkbox">
          <input
            type="checkbox"
            checked={approved}
            disabled={!!busy}
            onChange={(event) => setApproved(event.target.checked)}
          />
          I approve this exact title and text for connected assistants to read.
        </label>
      )}
      <div className="button-row">
        <Button type="submit" disabled={!!busy || !valid}>
          {approval ? "Approve and share copy" : "Save as private memory"}
        </Button>
        <Button secondary disabled={!!busy} onClick={cancel}>
          Cancel
        </Button>
      </div>
    </form>
  );
}
