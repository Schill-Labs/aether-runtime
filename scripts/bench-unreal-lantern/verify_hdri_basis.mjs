import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import path from 'node:path'

const [sourcePath, receiptPath, threeRoot] = process.argv.slice(2)
assert(sourcePath && receiptPath && threeRoot, "Expected HDR path, receipt path and installed Three.js directory")
const { HDRLoader } = await import(pathToFileURL(path.resolve(threeRoot, 'examples/jsm/loaders/HDRLoader.js')))
const { FloatType } = await import(pathToFileURL(path.resolve(threeRoot, 'build/three.module.js')))
const source = readFileSync(sourcePath)
const sourceHash = createHash('sha256').update(source).digest('hex')
assert.equal(sourceHash, '6e677b7421f4a14f0844dece04243c4ab3f4bf1a05bf4bb79e29368b3ecc7746')
const hdr = new HDRLoader().setDataType(FloatType).parse(
  source.buffer.slice(source.byteOffset, source.byteOffset + source.byteLength),
)
const { data, width, height, flipY } = hdr
assert.equal(flipY, true)
assert.equal(width, 2048)
assert.equal(height, 1024)

const wrap = (n, size) => ((n % size) + size) % size
const unit = (v) => v.map((n) => n / Math.hypot(...v))
const ua = ([x,y,z]) => [wrap(Math.atan2(z,x)/(2*Math.PI)+.5, 1), .5-Math.asin(y)/Math.PI]
function uue([x,y,z], yaw) {
  // Three world to UE world (x,z,y), then native capture Z rotation.
  const c = Math.cos(yaw*Math.PI/180), s = Math.sin(yaw*Math.PI/180)
  const qx = c*x - s*z, qy = s*x + c*z, qz = y
  // Native cubemap import's Ret.X, Ret.Z, Ret.Y -> long-lat.
  return [wrap(.5+Math.atan2(qx,-qy)/(2*Math.PI),1), Math.acos(qz)/Math.PI]
}
function bilerp([u,v], texelOffset) {
  const x = u*width + texelOffset, y = v*height + texelOffset
  const x0 = Math.floor(x), y0 = Math.floor(y)
  const fx = x-x0, fy = y-y0
  const texels = [[x0,y0],[x0+1,y0],[x0,y0+1],[x0+1,y0+1]].map(([px,py]) => [
    wrap(px,width), Math.min(height-1,Math.max(0,py)),
  ])
  const blend = [(1-fx)*(1-fy),fx*(1-fy),(1-fx)*fy,fx*fy]
  const rgb = [0,1,2].map((channel) => texels.reduce((sum,[px,py],i) =>
    sum+data[(py*width+px)*4+channel]*blend[i], 0))
  return { texels, rgb }
}
const directions = [
  [0.42,0.65,0.55], [-0.76,0.29,0.47], [0.63,-0.73,-0.25],
  [-0.92,-0.18,0.006], [-0.51,0.84,-0.13], [0.13,-0.55,0.81],
]
const probes = directions.map((raw) => {
  const direction = unit(raw)
  const three = ua(direction)
  const previous = uue(direction,0)
  const corrected = uue(direction,270)
  assert(Math.abs(wrap(previous[0]-three[0],1)-.25)<1e-12)
  assert(three.every((n,i) => Math.abs(n-corrected[i])<1e-12))
  assert.equal(three[1] < .5,direction[1] > 0)
  const common = bilerp(three,-.5)
  const aligned = bilerp(corrected,-.5)
  assert.deepEqual(aligned.texels, common.texels)
  assert(aligned.rgb.every((n,i) => Math.abs(n-common.rgb[i])<1e-9))
  return { direction, sourceUv:three, sourceTexels:common.texels,
    commonInterpolationRgb:common.rgb, previousUeNativeRgb:bilerp(previous,0).rgb,
    correctedUeNativeRgb:bilerp(corrected,0).rgb }
})
const receipt = { sourceHash, width,height,flipY, probes,
  sceneYawDegrees:0, ueNativeCaptureAngleDegrees:270,
  notes:'Corrected direction matches normalized HDR coordinates and exact texels and weights with common texel centers. UE native long-lat stage uses a distinct +0.5 texel footprint relative to hardware bilerp followed by its cube/sky filters.' }
writeFileSync(receiptPath,JSON.stringify(receipt,null,2)+'\n')
assert.equal(probes.length,6)
console.log(JSON.stringify(probes.map(({direction,sourceUv,commonInterpolationRgb,previousUeNativeRgb,correctedUeNativeRgb})=>[
  direction,sourceUv,commonInterpolationRgb,previousUeNativeRgb,correctedUeNativeRgb,
])))
