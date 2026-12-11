import { brotliDecompressSync, gunzipSync } from 'node:zlib'
import { describe, expect, it } from 'vitest'
import { copiesOf } from './precompress'

const text = Buffer.from('the same words again and again. '.repeat(200))

describe('copiesOf', () => {
  it('stores a script as brotli and as gzip, and both read back', () => {
    const copies = copiesOf('index-X9yN6mCH.js', text)
    expect(copies.map((copy) => copy.suffix)).toEqual(['.br', '.gz'])
    const [brotli, gzip] = copies
    expect(brotliDecompressSync(brotli!.data).equals(text)).toBe(true)
    expect(gunzipSync(gzip!.data).equals(text)).toBe(true)
  })

  it('leaves alone what is packed already, and what is too small to gain', () => {
    expect(copiesOf('inter.woff2', text)).toEqual([])
    expect(copiesOf('banner.png', text)).toEqual([])
    expect(copiesOf('robots.json', Buffer.from('{}'))).toEqual([])
  })

  it('does not compress its own copies on a second build over the same folder', () => {
    expect(copiesOf('index.js.gz', text)).toEqual([])
    expect(copiesOf('index.js.br', text)).toEqual([])
  })
})
