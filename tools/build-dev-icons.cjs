/**
 * The icons of Halcyon Dev, made from the brand's own.
 *
 * The development build is installed beside the one from the Store, so the two have to be told
 * apart in the taskbar, the Start menu and the notification area. The same envelope, on violet
 * instead of the brand's red, and with a DEV band from 64px up, where the letters can be read.
 * Never blue: that is the colour of the other mail programs in the same taskbar.
 *
 * Recoloured from the hand-drawn sizes in assets/brand/ico rather than drawn again, so the stroke
 * keeps the weight the designer gave it at each size. A browser does the pixels, because the
 * repository already has one and no image library.
 *
 *   node tools/build-dev-icons.cjs
 *
 * Writes src-tauri/icons/dev, which is committed like the other icons.
 */
const fs = require('node:fs')
const path = require('node:path')

const { chromium } = require('playwright')

const root = path.resolve(__dirname, '..')
const brand = path.join(root, 'assets', 'brand', 'ico')
const out = path.join(root, 'src-tauri', 'icons', 'dev')

const RED = [236, 48, 19]
const VIOLET = [107, 63, 224]
const BAND = [54, 28, 128]

const SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
const TRAY = [16, 20, 24, 32, 40, 48]

/** An .ico is a directory of images; Windows has read PNGs in one since Vista. */
function ico(images) {
  const head = Buffer.alloc(6 + images.length * 16)
  head.writeUInt16LE(1, 2)
  head.writeUInt16LE(images.length, 4)

  let offset = head.length
  images.forEach(({ size, png }, index) => {
    const at = 6 + index * 16
    head.writeUInt8(size === 256 ? 0 : size, at)
    head.writeUInt8(size === 256 ? 0 : size, at + 1)
    head.writeUInt16LE(1, at + 4)
    head.writeUInt16LE(32, at + 6)
    head.writeUInt32LE(png.length, at + 8)
    head.writeUInt32LE(offset, at + 12)
    offset += png.length
  })

  return Buffer.concat([head, ...images.map(({ png }) => png)])
}

async function draw(page, size) {
  const drawn = path.join(brand, `halcyon-${String(size)}.png`)
  const source = fs.existsSync(drawn) ? drawn : path.join(brand, 'halcyon-256.png')

  const url = await page.evaluate(
    async ([data, side, red, violet, band]) => {
      const image = document.createElement('img')
      image.src = `data:image/png;base64,${data}`
      await image.decode()

      const canvas = document.createElement('canvas')
      canvas.width = canvas.height = side
      const context = canvas.getContext('2d')
      context.imageSmoothingQuality = 'high'
      context.drawImage(image, 0, 0, side, side)

      // Every pixel is somewhere between the red and white. Blue travels furthest between them,
      // so it says where, and the same place between the violet and white is the new colour.
      const pixels = context.getImageData(0, 0, side, side)
      for (let i = 0; i < pixels.data.length; i += 4) {
        const white = Math.min(1, Math.max(0, (pixels.data[i + 2] - red[2]) / (255 - red[2])))
        for (let c = 0; c < 3; c += 1) {
          pixels.data[i + c] = Math.round(violet[c] + (255 - violet[c]) * white)
        }
      }
      context.putImageData(pixels, 0, 0)

      if (side >= 64) {
        const top = Math.round(side * 0.785)
        context.globalCompositeOperation = 'source-atop'
        context.fillStyle = `rgb(${band.join(' ')})`
        context.fillRect(0, top, side, side - top)
        context.fillStyle = '#fff'
        context.font = `700 ${String(Math.round(side * 0.165))}px "Segoe UI", sans-serif`
        context.letterSpacing = `${String(side * 0.02)}px`
        context.textAlign = 'center'
        context.textBaseline = 'middle'
        context.fillText('DEV', side / 2 + side * 0.01, top + (side - top) / 2 + side * 0.008)
      }

      return canvas.toDataURL('image/png')
    },
    [fs.readFileSync(source).toString('base64'), size, RED, VIOLET, BAND],
  )

  return Buffer.from(url.split(',')[1], 'base64')
}

async function main() {
  fs.mkdirSync(path.join(out, 'tray'), { recursive: true })

  const browser = await chromium.launch()
  try {
    const page = await browser.newPage()
    const images = []
    for (const size of SIZES) images.push({ size, png: await draw(page, size) })
    const at = (size) => images.find((image) => image.size === size).png

    fs.writeFileSync(path.join(out, 'icon.ico'), ico(images))
    fs.writeFileSync(path.join(out, '32x32.png'), at(32))
    fs.writeFileSync(path.join(out, '128x128.png'), at(128))
    fs.writeFileSync(path.join(out, '128x128@2x.png'), at(256))
    for (const size of TRAY) {
      fs.writeFileSync(path.join(out, 'tray', `halcyon-${String(size)}.png`), at(size))
    }
    console.log(`wrote ${String(SIZES.length)} sizes to ${out}`)
  } finally {
    await browser.close()
  }
}

main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
