import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, writeFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { preview } from 'vite'

assert(process.argv[2], 'Usage: node scripts/check-webgl-recovery.mjs <output directory>')
const output=resolve(process.argv[2])
await mkdir(output,{recursive:true})
const server=await preview({build:{outDir:'dist'},preview:{host:'127.0.0.1',port:0}})
const url='http://127.0.0.1:'+server.httpServer.address().port+'/'
const browser=await chromium.launch({channel:'chrome'})
const rows=[]
try{
  for(const scene of ['photoreal_studio','atrium']){
    const context=await browser.newContext({viewport:{width:1280,height:720},deviceScaleFactor:1})
    try{
      const p=await context.newPage()
      p.on('pageerror',error=>console.error(error.message))
      p.on('console',msg=>{if(/context|webgl error/i.test(msg.text())) console.log(msg.text())})
      await p.goto(url)
      await p.waitForFunction(() => window.aether?.sceneName === 'atrium' && aether.time.elapsed > 0 && aether.renderer.drawCalls > 0)
      if (scene === 'photoreal_studio') {
        await p.getByRole('button', { name: 'Photoreal studio' }).click()
        await p.waitForFunction(() => aether.sceneName === 'photoreal_studio')
      }
      // Freeze the actual authored frame so a comparison covers the GL rebuild.
      await p.evaluate(()=>aether.setPaused(true))
      const observe=()=>p.evaluate(()=>{
        const {renderer}=aether.renderer
        const gl=renderer.getContext()
        const gpu=gl.getExtension('WEBGL_debug_renderer_info')
        return {
          scene:aether.sceneName, eye:aether.fly.camera.position.toArray(), fov:aether.fly.camera.fov,
          viewport:[gl.drawingBufferWidth,gl.drawingBufferHeight],
          gpu:gpu?gl.getParameter(gpu.UNMASKED_RENDERER_WEBGL):null,
          model:aether.world.tagged('gltf').length,elapsed:aether.time.elapsed,
          environment_source_length:aether.scene.environment?.image?.data?.length,
          studio_probe:aether.scene.environment?.isRenderTargetTexture && aether.scene.environment?.isCubeTexture,
          exposure:renderer.toneMappingExposure,
        }
      })
      const before=await observe()
      assert(before.gpu && !/swiftshader|software|microsoft basic/i.test(before.gpu), 'Browser did not report hardware GPU acceleration')
      const snapshot=(stage)=>p.locator('#viewport').screenshot({
        path:resolve(output,scene+'-'+stage+'.png'),style:'.overlay { visibility: hidden !important; }',
      })
      const frameBefore=await snapshot('before')
      const lose=()=>p.evaluate(()=>{
        aether.setPaused(false)
        const gl=aether.renderer.renderer.getContext()
        window.lossExtension=gl.getExtension('WEBGL_lose_context')
        if(!window.lossExtension) throw new Error('WebGL loss extension unavailable')
        window.lossExtension.loseContext()
      })
      await lose()
      await p.locator('#graphics-recovery-status').getByText('Restoring graphics…').waitFor({state:'visible',timeout:2000})
      if(scene==='photoreal_studio') await p.getByRole('button',{name:'Reload app'}).waitFor({state:'visible',timeout:4000})
      const lost=await p.evaluate(()=>({lost:aether.renderer.contextLost, elapsed:aether.time.elapsed}))
      assert(lost.lost)
      assert.equal(lost.elapsed,before.elapsed)
      await p.evaluate(()=>{
        aether.setPaused(true)
        window.lossExtension.restoreContext()
      })
      await p.locator('#graphics-recovery').waitFor({state:'hidden',timeout:5000})
      await p.evaluate(async()=>{for(let i=0;i<5;i++) await new Promise(requestAnimationFrame)})
      const after=await observe()
      assert.deepEqual(after,before)
      const frameAfter=await snapshot('after')
      const hash=(bytes)=>createHash('sha256').update(bytes).digest('hex')
      const result={scene,before,after,sha256_before:hash(frameBefore),sha256_after:hash(frameAfter),identical:frameBefore.equals(frameAfter)}
      console.log(JSON.stringify(result))
      if(scene==='photoreal_studio'){
        await lose()
        const retry=p.getByRole('button',{name:'Reload app'})
        await retry.waitFor({state:'visible',timeout:5000})
        await Promise.all([p.waitForEvent('framenavigated'),retry.click()])
        await p.waitForFunction(() => window.aether?.sceneName === 'photoreal_studio' && aether.renderer.drawCalls > 0)
        result.reload_preserved_scene=new URL(p.url()).searchParams.get('scene')==='photoreal_studio'
        assert(result.reload_preserved_scene)
      }
      rows.push(result)
    } finally {await context.close()}
  }
  await writeFile(resolve(output,'receipt.json'),JSON.stringify(rows,null,2)+'\n')
  assert(rows.every(row=>row.identical),'A restored scene differed')
}finally{
  await browser.close()
  await new Promise(done=>server.httpServer.close(done))
}
