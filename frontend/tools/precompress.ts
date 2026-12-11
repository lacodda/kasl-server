import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'
import type { Plugin } from 'vite'

/** What is worth compressing: text. The images and fonts are packed already. */
const TEXT = /\.(js|css|html|svg|json|webmanifest)$/

/** Below this a file fits one packet either way, and its headers outweigh it. */
const WORTH_IT_BYTES = 1024

/** A compressed copy of a file: the suffix it is stored under, and its bytes. */
interface Copy {
  suffix: '.br' | '.gz'
  data: Buffer
}

/**
 * The compressed copies to store beside a file, or none where compressing it
 * saves nothing.
 */
export function copiesOf(name: string, content: Buffer): Copy[] {
  if (!TEXT.test(name) || content.length < WORTH_IT_BYTES) return []
  const copies: Copy[] = [
    {
      suffix: '.br',
      data: brotliCompressSync(content, {
        params: {
          [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY,
          [constants.BROTLI_PARAM_SIZE_HINT]: content.length,
        },
      }),
    },
    { suffix: '.gz', data: gzipSync(content, { level: 9 }) },
  ]
  return copies.filter((copy) => copy.data.length < content.length)
}

/**
 * Stores every text file of the build twice more, as brotli and as gzip.
 *
 * The build is embedded in the server (ADR 0012), which answers a browser with
 * the copy it takes. Compressed here, once and at the highest setting, rather
 * than on every request: the files never change after the build, and the
 * server needs no compressor of its own for them.
 */
export function precompress(): Plugin {
  let outDir = ''
  return {
    name: 'kasl-precompress',
    apply: 'build',
    configResolved(config) {
      outDir = join(config.root, config.build.outDir)
    },
    // Once everything is written, the files copied from `public` included -
    // and not at `closeBundle`, which a failed build reaches too.
    writeBundle() {
      let before = 0
      let after = 0
      for (const entry of readdirSync(outDir, { recursive: true, withFileTypes: true })) {
        if (!entry.isFile()) continue
        const path = join(entry.parentPath, entry.name)
        const content = readFileSync(path)
        const copies = copiesOf(entry.name, content)
        for (const copy of copies) writeFileSync(path + copy.suffix, copy.data)
        const gzip = copies.find((copy) => copy.suffix === '.gz')
        if (gzip) {
          before += content.length
          after += gzip.data.length
        }
      }
      this.info(`compressed ${(before / 1000).toFixed(0)} kB of text to ${(after / 1000).toFixed(0)} kB of gzip`)
    },
  }
}
