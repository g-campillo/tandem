// Reads the files a user attached to a message and turns them into the content blocks
// Claude gets before the message's text. The limits match crates/tandem-core/src/attachment.rs.

import fs from 'node:fs/promises';
import path from 'node:path';
import { codedError } from './session.mjs';

export const LIMITS = {
  count: 10,
  text: 256 * 1024,
  image: 3_750_000,
  pdf: 10 * 1024 * 1024,
  total: 16 * 1024 * 1024,
};

/** How much of a file is read to tell its kind. */
const HEAD_BYTES = 16;

const TOO_MANY = 'Attach at most 10 files to one message.';
const TOO_MUCH = 'These files add up to more than 16 MB, the limit for one message.';
const UNSUPPORTED = 'Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs';
const TOO_LARGE = {
  text: 'it is larger than 256 KB, the limit for a text file',
  image: 'it is larger than 3.75 MB, the limit for an image',
  pdf: 'it is larger than 10 MB, the limit for a PDF',
};

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG = [0xff, 0xd8, 0xff];

/** Whether `bytes` holds `signature` (a byte list or an ASCII string) at `offset`. */
function hasAt(bytes, offset, signature) {
  const expected = typeof signature === 'string' ? Buffer.from(signature, 'latin1') : signature;
  if (bytes.length < offset + expected.length) {
    return false;
  }
  for (let index = 0; index < expected.length; index += 1) {
    if (bytes[offset + index] !== expected[index]) {
      return false;
    }
  }
  return true;
}

/**
 * 'image/png' | 'image/jpeg' | 'image/gif' | 'image/webp' | 'application/pdf' | null, from
 * the first bytes.
 */
export function mediaTypeOf(head) {
  if (hasAt(head, 0, PNG)) {
    return 'image/png';
  }
  if (hasAt(head, 0, JPEG)) {
    return 'image/jpeg';
  }
  if (hasAt(head, 0, 'GIF87a') || hasAt(head, 0, 'GIF89a')) {
    return 'image/gif';
  }
  if (hasAt(head, 0, 'RIFF') && hasAt(head, 8, 'WEBP')) {
    return 'image/webp';
  }
  if (hasAt(head, 0, '%PDF-')) {
    return 'application/pdf';
  }
  return null;
}

/**
 * UTF-8 without NUL bytes. With `partial`, a character cut off at the end of `bytes` still
 * counts, because `bytes` is only the start of the file.
 */
function isText(bytes, partial) {
  if (bytes.includes(0)) {
    return false;
  }
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes, { stream: partial });
    return true;
  } catch {
    return false;
  }
}

/** The first `HEAD_BYTES` of `file`, or fewer when the file is shorter. */
async function readHead(file) {
  const handle = await fs.open(file, 'r');
  try {
    const { buffer, bytesRead } = await handle.read(Buffer.alloc(HEAD_BYTES), 0, HEAD_BYTES, 0);
    return buffer.subarray(0, bytesRead);
  } finally {
    await handle.close();
  }
}

/** The content blocks for one file of `kind` whose bytes are `content`. */
function blocksFor(file, kind, mediaType, content) {
  switch (kind) {
    case 'image':
      return [
        { type: 'text', text: `Attached image: ${file}` },
        {
          type: 'image',
          source: { type: 'base64', media_type: mediaType, data: content.toString('base64') },
        },
      ];
    case 'pdf':
      return [
        { type: 'text', text: `Attached PDF: ${file}` },
        {
          type: 'document',
          source: {
            type: 'base64',
            media_type: 'application/pdf',
            data: content.toString('base64'),
          },
        },
      ];
    default:
      return [
        { type: 'text', text: `<file path="${file}">\n${content.toString('utf8')}\n</file>` },
      ];
  }
}

/** The content blocks for the files at the absolute `paths`, in order. */
export async function readAttachments(paths, limits = LIMITS) {
  if (paths === undefined) {
    return [];
  }
  if (
    !Array.isArray(paths) ||
    !paths.every((file) => typeof file === 'string' && path.isAbsolute(file))
  ) {
    throw codedError('bad_request', 'Attachments must be absolute paths.');
  }
  if (paths.length > limits.count) {
    throw codedError('attachment', TOO_MANY);
  }
  const blocks = [];
  let total = 0;
  for (const file of paths) {
    const refuse = (reason) =>
      codedError('attachment', `Could not attach ${path.basename(file)}: ${reason}.`);
    let stat;
    try {
      stat = await fs.stat(file);
    } catch {
      throw refuse('it cannot be read');
    }
    if (stat.isDirectory()) {
      throw refuse('it is a folder');
    }
    if (!stat.isFile()) {
      throw refuse('it is not a regular file');
    }
    let head;
    try {
      head = await readHead(file);
    } catch {
      throw refuse('it cannot be read');
    }
    const mediaType = mediaTypeOf(head);
    let kind = 'text';
    if (mediaType === 'application/pdf') {
      kind = 'pdf';
    } else if (mediaType !== null) {
      kind = 'image';
    } else if (!isText(head, true)) {
      // Refused before the size, as attachment.rs does.
      throw refuse(UNSUPPORTED);
    }
    if (stat.size > limits[kind]) {
      throw refuse(TOO_LARGE[kind]);
    }
    total += stat.size;
    if (total > limits.total) {
      throw codedError('attachment', TOO_MUCH);
    }
    let content;
    try {
      content = await fs.readFile(file);
    } catch {
      throw refuse('it cannot be read');
    }
    if (kind === 'text' && !isText(content, false)) {
      throw refuse(UNSUPPORTED);
    }
    blocks.push(...blocksFor(file, kind, mediaType, content));
  }
  return blocks;
}

/**
 * The message content: the text alone, or the blocks then the text block last. Text with
 * nothing but white space adds no block, because Claude's API refuses an empty text block.
 */
export function userContent(text, blocks) {
  if (blocks.length === 0) {
    return text;
  }
  return text.trim() === '' ? blocks : [...blocks, { type: 'text', text }];
}
