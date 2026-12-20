import { constants } from "node:fs";
import { lstat, open, opendir, realpath, rename, unlink } from "node:fs/promises";
import { isAbsolute, join } from "node:path";
import { randomUUID } from "node:crypto";
import { z } from "zod";

const MAX_CATALOGUE = 4 * 1024 * 1024;
const MAX_INBOX = 200;
const trimmed = (limit) =>
  z.string().trim().min(1).refine((value) => [...value].length <= limit);

export const idSchema = z.string().uuid().refine((id) => id === id.toLowerCase());
export const titleSchema = trimmed(160).refine((value) => !/[\p{Cc}]/u.test(value));
export const textSchema = trimmed(4000).refine(
  (value) => !/[\p{Cc}]/u.test(value.replace(/[\r\n\t]/g, "")),
);
const catalogueSchema = z.strictObject({
  version: z.literal(1),
  items: z.array(z.strictObject({ id: idSchema, title: titleSchema, text: textSchema })).max(200),
});

async function directory(path) {
  if (!(await lstat(path)).isDirectory() || (await realpath(path)) !== path) {
    throw new Error("Sharing requires a real directory.");
  }
}

async function boundedJson(path) {
  const file = await open(
    path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
  );
  try {
    const metadata = await file.stat();
    if (!metadata.isFile() || metadata.size > MAX_CATALOGUE) {
      throw new Error("Invalid approved catalogue.");
    }
    const bytes = Buffer.alloc(Math.min(metadata.size + 1, MAX_CATALOGUE + 1));
    let offset = 0;
    while (offset < bytes.length) {
      const { bytesRead } = await file.read(bytes, offset, bytes.length - offset, offset);
      if (!bytesRead) break;
      offset += bytesRead;
    }
    if (offset !== metadata.size) throw new Error("Approved catalogue changed during read.");
    return catalogueSchema.parse(JSON.parse(bytes.subarray(0, offset).toString("utf8")));
  } finally {
    await file.close();
  }
}

function words(value) {
  return value.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
}

const STOP = new Set(["the", "and", "is", "where", "how", "what", "for", "a", "an", "to", "of", "about", "please", "find", "me", "show"]);

export async function openProjection(approvedPath) {
  if (!isAbsolute(approvedPath)) throw new Error("Use an absolute Approved directory path.");
  const root = await realpath(approvedPath);
  const published = join(root, "Published");
  const inbox = join(root, "Inbox");
  await directory(published);
  await directory(inbox);

  async function items() {
    // Never cache a catalogue across calls. Revocation takes effect on the next read.
    await directory(published);
    const catalogue = await boundedJson(join(published, "catalogue.json"));
    if (new Set(catalogue.items.map(({ id }) => id)).size !== catalogue.items.length) {
      throw new Error("Invalid approved catalogue.");
    }
    return catalogue.items;
  }

  // Serialize writes made by this process. The native inbox handles overflow
  // while the owner reviews suggestions from multiple clients.
  let queued = Promise.resolve();
  async function submit({ title, text, sourceIds }, client) {
    const operation = queued.then(async () => {
      await directory(inbox);
      const approved = new Set((await items()).map(({ id }) => id));
      if (sourceIds.some((id) => !approved.has(id))) {
        throw new Error("A referenced passage is no longer approved.");
      }
      let count = 0;
      for await (const entry of await opendir(inbox)) {
        if (++count >= MAX_INBOX) throw new Error("Review pending suggestions before submitting another.");
      }
      const id = randomUUID();
      const temporary = join(inbox, `.${id}.tmp`);
      const file = await open(temporary, "wx", 0o600);
      try {
        try {
          await file.writeFile(JSON.stringify({
            version: 1, id, title, text, submitted_by: client,
            submitted_at: Math.floor(Date.now() / 1000), approved_source_ids: sourceIds,
          }));
          await file.sync();
        } finally {
          await file.close();
        }
        await rename(temporary, join(inbox, `${id}.json`));
      } catch (error) {
        await unlink(temporary).catch(() => {});
        throw error;
      }
      return { suggestion_id: id, status: "pending_review" };
    });
    queued = operation.catch(() => {});
    return operation;
  }

  await items();
  return {
    async search(query) {
      const terms = [...new Set(words(query).filter((term) => !STOP.has(term)))].slice(0, 20);
      if (!terms.length) return [];
      return (await items()).map((item) => {
        const titleWords = new Set(words(item.title));
        const textWords = new Set(words(item.text));
        const score = terms.reduce(
          (sum, term) => sum + 3 * Number(titleWords.has(term)) + Number(textWords.has(term)), 0,
        );
        return { item, score };
      }).filter(({ score }) => score > 0).sort((a, b) => b.score - a.score)
        .slice(0, 8).map(({ item }) => ({
          id: item.id, title: item.title, excerpt: [...item.text].slice(0, 500).join(""),
        }));
    },
    async read(id) {
      return (await items()).find((item) => item.id === id) ?? null;
    },
    submit,
  };
}
