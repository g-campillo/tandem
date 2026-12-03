import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { LIMITS, mediaTypeOf, readAttachments, userContent } from '../src/attachments.mjs';

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const UNSUPPORTED = 'Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs';

let dir;

before(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tandem-attach-'));
});

after(() => {
  fs.rmSync(dir, { recursive: true, force: true });
});

/** Writes `content` to `name` in the test folder and returns its absolute path. */
function put(name, content) {
  const file = path.join(dir, name);
  fs.writeFileSync(file, content);
  return file;
}

function png(padding = 8) {
  return Buffer.concat([PNG_SIGNATURE, Buffer.alloc(padding, 7)]);
}

/** Rejects with a coded error whose code and message are the ones given. */
async function refused(promise, code, message) {
  await assert.rejects(promise, (error) => {
    assert.equal(error.code, code);
    assert.equal(error.message, message);
    return true;
  });
}

test('mediaTypeOf knows each image signature and PDF', () => {
  assert.equal(mediaTypeOf(PNG_SIGNATURE), 'image/png');
  assert.equal(mediaTypeOf(Buffer.from([0xff, 0xd8, 0xff, 0xe0])), 'image/jpeg');
  assert.equal(mediaTypeOf(Buffer.from('GIF87a')), 'image/gif');
  assert.equal(mediaTypeOf(Buffer.from('GIF89a')), 'image/gif');
  assert.equal(mediaTypeOf(Buffer.from('RIFF\x00\x00\x00\x00WEBPVP8 ', 'latin1')), 'image/webp');
  assert.equal(mediaTypeOf(Buffer.from('%PDF-1.7')), 'application/pdf');
  assert.equal(mediaTypeOf(Buffer.from('RIFF')), null);
  assert.equal(mediaTypeOf(Buffer.from('fn main() {}')), null);
  assert.equal(mediaTypeOf(Buffer.alloc(0)), null);
});

test('no attachments give no blocks', async () => {
  assert.deepEqual(await readAttachments(undefined), []);
  assert.deepEqual(await readAttachments([]), []);
});

test('a text file becomes one file block', async () => {
  const file = put('notes.md', 'héllo\nworld');
  assert.deepEqual(await readAttachments([file]), [
    { type: 'text', text: `<file path="${file}">\nhéllo\nworld\n</file>` },
  ]);
});

test('a PNG becomes a text block that names it and an image block', async () => {
  const bytes = png();
  const file = put('shot.png', bytes);
  assert.deepEqual(await readAttachments([file]), [
    { type: 'text', text: `Attached image: ${file}` },
    { type: 'image', source: { type: 'base64', media_type: 'image/png', data: bytes.toString('base64') } },
  ]);
});

test('a PDF becomes a text block that names it and a document block', async () => {
  const bytes = Buffer.from('%PDF-1.7\n%\xe2\xe3\n1 0 obj\n', 'latin1');
  const file = put('spec.pdf', bytes);
  assert.deepEqual(await readAttachments([file]), [
    { type: 'text', text: `Attached PDF: ${file}` },
    {
      type: 'document',
      source: { type: 'base64', media_type: 'application/pdf', data: bytes.toString('base64') },
    },
  ]);
});

test('the blocks keep the order of the files', async () => {
  const first = put('first.txt', 'one');
  const image = put('second.png', png());
  const last = put('third.txt', 'three');
  const blocks = await readAttachments([first, image, last]);
  assert.deepEqual(
    blocks.map((block) => block.type),
    ['text', 'text', 'image', 'text'],
  );
  assert.ok(blocks[0].text.includes(first));
  assert.equal(blocks[1].text, `Attached image: ${image}`);
  assert.ok(blocks[3].text.includes(last));
});

test('a text file one byte over its limit is refused', async () => {
  const limits = { ...LIMITS, text: 4 };
  assert.equal((await readAttachments([put('four.txt', 'abcd')], limits)).length, 1);
  await refused(
    readAttachments([put('five.txt', 'abcde')], limits),
    'attachment',
    'Could not attach five.txt: it is larger than 256 KB, the limit for a text file.',
  );
});

test('an image one byte over its limit is refused', async () => {
  const limits = { ...LIMITS, image: 16 };
  assert.equal((await readAttachments([put('fits.png', png(8))], limits)).length, 2);
  await refused(
    readAttachments([put('big.png', png(9))], limits),
    'attachment',
    'Could not attach big.png: it is larger than 3.75 MB, the limit for an image.',
  );
});

test('a PDF over its limit is refused', async () => {
  const limits = { ...LIMITS, pdf: 8 };
  await refused(
    readAttachments([put('long.pdf', '%PDF-1.7\n')], limits),
    'attachment',
    'Could not attach long.pdf: it is larger than 10 MB, the limit for a PDF.',
  );
});

test('files that add up to more than the total are refused', async () => {
  const limits = { ...LIMITS, total: 5 };
  const a = put('a.txt', 'abc');
  const b = put('b.txt', 'de');
  assert.equal((await readAttachments([a, b], limits)).length, 2);
  await refused(
    readAttachments([a, put('c.txt', 'def')], limits),
    'attachment',
    'These files add up to more than 16 MB, the limit for one message.',
  );
});

test('a file with a NUL byte is refused', async () => {
  await refused(
    readAttachments([put('data.bin', Buffer.from('ab\u0000cd'))]),
    'attachment',
    `Could not attach data.bin: ${UNSUPPORTED}.`,
  );
});

test('a NUL byte after the first bytes is refused too', async () => {
  const content = Buffer.concat([Buffer.from('a'.repeat(100)), Buffer.from([0]), Buffer.from('b')]);
  await refused(
    readAttachments([put('late.bin', content)]),
    'attachment',
    `Could not attach late.bin: ${UNSUPPORTED}.`,
  );
});

test('invalid UTF-8 is refused', async () => {
  const content = Buffer.concat([Buffer.from('a'.repeat(100)), Buffer.from([0xc3, 0x28])]);
  await refused(
    readAttachments([put('latin.txt', content)]),
    'attachment',
    `Could not attach latin.txt: ${UNSUPPORTED}.`,
  );
});

test('a multi-byte character cut by the first bytes is still text', async () => {
  const content = `${'a'.repeat(15)}é and more`;
  const file = put('cut.txt', content);
  assert.deepEqual(await readAttachments([file]), [
    { type: 'text', text: `<file path="${file}">\n${content}\n</file>` },
  ]);
});

test('an empty file is text', async () => {
  const file = put('empty.txt', '');
  assert.deepEqual(await readAttachments([file]), [
    { type: 'text', text: `<file path="${file}">\n\n</file>` },
  ]);
});

test('a missing file cannot be read', async () => {
  await refused(
    readAttachments([path.join(dir, 'gone.txt')]),
    'attachment',
    'Could not attach gone.txt: it cannot be read.',
  );
});

test('a folder is refused', async () => {
  const folder = path.join(dir, 'src');
  fs.mkdirSync(folder, { recursive: true });
  await refused(readAttachments([folder]), 'attachment', 'Could not attach src: it is a folder.');
});

test('a device is not a regular file', async () => {
  await refused(
    readAttachments(['/dev/null']),
    'attachment',
    'Could not attach null: it is not a regular file.',
  );
});

test('a relative path or anything but a list of strings is a bad request', async () => {
  for (const paths of [['notes.md'], [42], 'notes.md', null, {}]) {
    await refused(readAttachments(paths), 'bad_request', 'Attachments must be absolute paths.');
  }
});

test('more than ten files are refused before any is read', async () => {
  const paths = Array.from({ length: 11 }, (_, index) => path.join(dir, `missing-${index}.txt`));
  await refused(readAttachments(paths), 'attachment', 'Attach at most 10 files to one message.');
});

test('userContent without blocks is the text alone', () => {
  assert.equal(userContent('hello', []), 'hello');
});

test('userContent with blocks ends with the text block', () => {
  const blocks = [{ type: 'text', text: 'Attached image: /a.png' }, { type: 'image', source: {} }];
  assert.deepEqual(userContent('hello', blocks), [...blocks, { type: 'text', text: 'hello' }]);
});

test('userContent with blocks and no text adds no empty text block', () => {
  const blocks = [{ type: 'text', text: '<file path="/a.txt">\na\n</file>' }];
  assert.deepEqual(userContent('', blocks), blocks);
  assert.deepEqual(userContent(' \n', blocks), blocks);
});
