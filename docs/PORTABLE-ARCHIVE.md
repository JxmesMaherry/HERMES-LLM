# Portable archive preview

The Archive page keeps original documents, imported conversations and saved
memories in an Anamnesis folder you can move between Macs. It works without an Ollama model or Open WebUI
sign-in. The archive relies on your drive's encryption for protection at rest.

## Create and verify an archive

1. Connect and unlock your encrypted external drive. See
   [Apple's guide to encrypted disk formats](https://support.apple.com/guide/disk-utility/file-system-formats-dsku19ed921c/mac).
   For a trial, a dedicated folder with sample files is enough.
2. Open **Archive → Create archive** in the Anamnesis development build. Select
   the mounted drive or a folder on that drive. Anamnesis creates a subfolder
   called `Anamnesis` and checks for an existing item before writing.
3. Select **Import documents**. Choose up to 100 PDFs, text files or Markdown
   files per batch, up to 50 MiB each. Anamnesis copies each file, leaving the
   source in place. The same filename and contents count as an existing
   original. Changed contents keep a second copy.
4. Choose **Verify archive** to check documents, conversation snapshots and
   the memory file against their saved SHA-256 fingerprints. Import and verification reports show
   totals and the first 20 file errors.

## Import ChatGPT and Claude conversations

1. Request a data export in each provider's account settings. Download and
   keep your exports in a private location. See the official
   [ChatGPT export guide](https://help.openai.com/en/articles/7260999-exporting-your-chatgpt-history-and-data)
   and [Claude export guide](https://support.claude.com/en/articles/9450526-export-your-claude-data).
2. Open your SSD archive in Anamnesis. Under **Imported conversations**, select
   **Import ChatGPT export** or **Import Claude export**. Pick the data export
   ZIP or select the conversation JSON files. Anamnesis reads
   `conversations.json` and numbered files such as `conversations-000.json`
   inside ZIPs. If a bundle contains a second ZIP, open that ZIP or select
   its extracted JSON files directly.
3. Check the import report for added snapshots, duplicates and errors. Select
   a saved title to read the transcript. An unchanged conversation record
   counts as a duplicate, including when it comes from a renamed export.
   Changed records keep a new snapshot alongside the previous one.

ChatGPT transcripts follow the branch selected when the export was created.
If the export has no branch selected and only one branch exists, Anamnesis
shows that branch. Claude transcripts show messages in export order.
Anamnesis retains each conversation's original JSON record, including branches
or content that the transcript cannot display. ZIPs are read locally.
Attachments, separate account files, HTML-only exports and provider memory
settings are outside this importer. Retain the original provider exports if
you want those files.

Each batch accepts up to 32 export files. Each conversation JSON file can
contain up to 128 MiB, and a ZIP can contain up to 512 MiB of conversation
JSON in total. Individual conversation records can contain up to 32 MiB of
source JSON. For a large split export, import its JSON files in smaller batches.

## Save and revise memories

Under **Archive → Saved memories**, choose **New memory** to save a note,
working method or preference. To link a memory to an imported chat, open its
transcript and choose **Save a memory from this chat**. Write the note you
want to keep and select **Save memory**. The saved memory links back to that
exact conversation snapshot, even if you import a later version of the chat.

Search matches words in the current title and text. **Edit memory** saves a
revision. Open **Earlier revisions** to read previous versions. **Delete
memory** removes the note and its revisions from the active archive after
confirmation. Its source conversation stays in the archive. Backup copies
may retain past versions. Memories are saved only when you choose to save
them and are available in the Archive screen.

## Ask questions about the archive

1. Open your SSD archive and import the material you want to search. Start
   Ollama and select an installed local model in **Chat**.
2. Turn on **Use SSD archive**. Choose **Enable semantic search** to
   download the local embedding model once. Keyword search is available
   immediately while the model is absent.
   [Ollama model details](https://ollama.com/library/nomic-embed-text:v1.5)
3. Ask a question. Semantic search can find wording such as “the hearing
   was postponed” when you ask “was the proceeding deferred?” Keyword
   matches still help with names, case numbers and exact phrases.
4. Select a numbered source below the answer to read the passage from the
   cited PDF page, transcript message or memory revision. **Page N · OCR**
   identifies text recognized from a scan. **Open original document** opens
   the archived copy in the Mac's default viewer.

Anamnesis uses Apple's local OCR for image-only PDF pages and for scans with a
short embedded header. It keeps PDF page numbers and preserves the original
files. Check recognized names, dates and figures against the scan.
[Apple Vision text recognition](https://developer.apple.com/documentation/vision/recognizing-text-in-images)

The first question builds the index and runs any needed OCR. Initial OCR
and embedding can take longer on a large archive. Anamnesis reuses the
in-memory index and embedding cache for later questions, and updates the
index after archive changes. If the embedding model is unavailable, Anamnesis
reports that the answer used keyword search. OCR and keyword search work
with the standard local chat model.

This preview indexes up to 128 MiB of passage text and titles per session,
up to 4 MiB per item and the first 2,500 pages per PDF. Semantic search
covers up to 4,096 passages per session. Keyword search covers the full
index, and Anamnesis shows partial coverage. Each answer receives at most six
passages. The index, questions, answers and citations stay in the running
Anamnesis session. Write each question so it can stand on its own.

## Move the archive or restore a copy

For scheduled snapshots and recovery after a drive failure, see [automatic encrypted SSD backups](BACKUPS.md). To move the working drive:

1. Wait for archive operations to finish, quit Anamnesis and make a separate
   encrypted backup of the entire `Anamnesis` folder, including hidden files.
   Eject the drive through Finder.
2. On the replacement Mac, install an Anamnesis build that supports the archive.
   Connect and unlock the drive, then choose **Archive → Open existing archive**
   and select its `Anamnesis` folder (or `HERMES` on an older SSD). For a restored copy, select the recovery folder containing `archive.json`.
3. Choose **Verify archive**. Compare the document and snapshot counts
   with the previous Mac or backup, and open a saved memory and its source
   before relying on the copy.

If the drive is disconnected or the path now contains a different archive,
Anamnesis reports it as unavailable. Once connected, use **Check drive** or
open the archive at its new path. Archive operations are designed for
directly attached storage. Anamnesis allows concurrent reads and coordinates
writes with an exclusive lock. Avoid syncing the live folder with cloud
drives or opening it over a network share.

## What's on disk

- `archive.json` records the format version, archive ID and creation time.
- `catalogue.json` records the original names, fingerprints, byte lengths and
  import dates. It is plain JSON and travels with the files. Anamnesis uses it as
  the reference for verification. Keep separate backup copies to detect a
  rollback or loss of the catalogue itself.
- `Originals/<document-version-id>/<filename>` holds the original bytes.
- `Conversations/catalogue.json` lists imported snapshots.
  `Conversations/<sha256>.json` contains each readable transcript and its
  source record. These are ordinary JSON files you can read independently.
- `memory.json` contains saved memories, their revisions and links to source
  snapshots. Anamnesis creates it when you first save a memory.
- `.archive.lock` is used to coordinate access. Keep it with the archive.

An interrupted import may leave a staged or unlisted copy on the drive.
Anamnesis verifies a previously written original before reusing it on retry.
If the drive fills up or the catalogue update fails, free space and retry the
same selection. Preserve the archive before investigating any reported
integrity error.

The existing Library search index, desktop chat history, Open WebUI data
and sign-in credentials are separate. Archive search has its own in-memory
index. [Approved sharing over MCP](MCP.md) describes the shared copies and memory review inbox stored inside the SSD archive.
For current app data, follow [the existing backup guide](SECURITY.md#backup-and-restore).
