import { useEffect, useState } from "react";
import { bridge, errorText } from "./bridge";
import { Button } from "./components";
import type { Controls } from "./Setup";
import type {
  ArchiveConversation,
  ArchiveConversationPage,
  ConversationImportReport,
  ConversationProvider,
  MemorySource,
} from "./types";

const PAGE_SIZE = 20;
const PROVIDER_NAMES = { chatgpt: "ChatGPT", claude: "Claude" };

export default function ArchiveConversations({
  busy,
  run,
  onImported,
  onRemember,
}: Pick<Controls, "busy" | "run"> & {
  onImported: () => void;
  onRemember?: (source: MemorySource) => void;
}) {
  const [page, setPage] = useState(0);
  const [catalogue, setCatalogue] = useState<ArchiveConversationPage | null>(
    null,
  );
  const [error, setError] = useState("");
  const [report, setReport] = useState<ConversationImportReport | null>(null);
  const [selected, setSelected] = useState<{
    id: string;
    conversation: ArchiveConversation;
  } | null>(null);

  useEffect(() => {
    let active = true;
    void bridge.archiveConversations(0).then(
      (result) => {
        if (active) setCatalogue(result);
      },
      (error: unknown) => {
        if (active) setError(errorText(error));
      },
    );
    return () => {
      active = false;
    };
  }, []);

  async function loadPage(index: number) {
    const result = await bridge.archiveConversations(index);
    setCatalogue(result);
    setPage(index);
    setError("");
    setSelected(null);
  }

  async function importExport(provider: ConversationProvider) {
    const result = await bridge.importArchiveConversations(provider);
    if (result) {
      setReport(result);
      onImported();
      await loadPage(0);
    }
  }

  return (
    <section className="panel archive-documents">
      <h2>Imported conversations</h2>
      <p>
        Select your provider’s data export ZIP or its conversation JSON files.
        Anamnesis reads them locally and saves the conversations to this drive.
      </p>
      <div className="button-row">
        {(["chatgpt", "claude"] as const).map((provider) => (
          <Button
            key={provider}
            disabled={!!busy || (!catalogue && !error)}
            onClick={() =>
              void run(
                `Importing ${PROVIDER_NAMES[provider]} conversations…`,
                () => importExport(provider),
              )
            }
          >
            Import {PROVIDER_NAMES[provider]} export
          </Button>
        ))}
      </div>
      {error && <p role="alert">{error}</p>}
      {report && (
        <div role="status">
          <p>
            {report.added} snapshots added · {report.unchanged} already archived
            · {report.failed} errors
          </p>
          {report.issues.length > 0 && (
            <ul>
              {report.issues.map((issue, index) => (
                <li key={index}>{issue}</li>
              ))}
            </ul>
          )}
        </div>
      )}
      {catalogue?.total === 0 && (
        <p>Your imported conversations will appear here.</p>
      )}
      {!!catalogue?.total && !selected && (
        <>
          <p>{catalogue.total.toLocaleString()} archived snapshots</p>
          <ul className="archive-conversation-list">
            {catalogue.entries.map((entry) => (
              <li key={entry.id}>
                <button
                  type="button"
                  disabled={!!busy}
                  onClick={() =>
                    void run("Opening conversation…", async () => {
                      setSelected({
                        id: entry.id,
                        conversation: await bridge.archiveConversation(
                          entry.id,
                        ),
                      });
                    })
                  }
                >
                  {entry.title}
                </button>
                <span>
                  {PROVIDER_NAMES[entry.provider]} · {entry.messages} messages ·
                  archived {formatDate(entry.imported_at)}
                </span>
              </li>
            ))}
          </ul>
          {catalogue.total > PAGE_SIZE && (
            <div className="button-row">
              <Button
                secondary
                disabled={!!busy || page === 0}
                onClick={() =>
                  void run("Loading conversations…", () => loadPage(page - 1))
                }
              >
                Previous page
              </Button>
              <span>
                Page {page + 1} of {Math.ceil(catalogue.total / PAGE_SIZE)}
              </span>
              <Button
                secondary
                disabled={!!busy || (page + 1) * PAGE_SIZE >= catalogue.total}
                onClick={() =>
                  void run("Loading conversations…", () => loadPage(page + 1))
                }
              >
                Next page
              </Button>
            </div>
          )}
        </>
      )}
      {selected && (
        <ArchiveTranscript
          conversation={selected.conversation}
          busy={busy}
          close={() => setSelected(null)}
          remember={
            onRemember &&
            (() =>
              onRemember({
                snapshot_id: selected.id,
                title: selected.conversation.title,
                provider: selected.conversation.provider,
              }))
          }
        />
      )}
    </section>
  );
}

export function ArchiveTranscript({
  conversation,
  busy,
  close,
  remember,
}: {
  conversation: ArchiveConversation;
  busy: string;
  close: () => void;
  remember?: () => void;
}) {
  return (
    <article className="archive-transcript" aria-label="Archived transcript">
      <div className="section-heading">
        <h3>{conversation.title}</h3>
      </div>
      <div className="button-row">
        {remember && (
          <Button disabled={!!busy} onClick={remember}>
            Save a memory from this chat
          </Button>
        )}
        <Button secondary disabled={!!busy} onClick={close}>
          Close transcript
        </Button>
      </div>
      <p>
        {PROVIDER_NAMES[conversation.provider]}
        {dateSuffix(conversation.created_at)}
      </p>
      {conversation.transcript_note && <p>{conversation.transcript_note}</p>}
      {conversation.messages.length === 0 && !conversation.transcript_note && (
        <p>This conversation has no readable messages.</p>
      )}
      {conversation.messages.map((message, index) => (
        <section key={index}>
          <h4>
            {message.role === "user"
              ? "You"
              : PROVIDER_NAMES[conversation.provider]}
            {dateSuffix(message.created_at)}
          </h4>
          <p>{message.text}</p>
        </section>
      ))}
    </article>
  );
}

function formatDate(value: number | string) {
  const date = new Date(typeof value === "number" ? value * 1000 : value);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleString();
}

function dateSuffix(value: number | string | null) {
  const date = value === null ? "" : formatDate(value);
  return date ? ` · ${date}` : "";
}
