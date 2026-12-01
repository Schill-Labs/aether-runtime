import { ShaderPass } from 'three/addons/postprocessing/ShaderPass.js'

/** Cheap screen-space reflection approximation — not Lumen, but a real GI-adjacent step. */
export const SSRShader = {
  uniforms: {
    tDiffuse: { value: null },
    intensity: { value: 0.28 },
    falloff: { value: 0.55 },
  },
  vertexShader: /* glsl */ `
    varying vec2 vUv;
    void main() {
      vUv = uv;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `,
  fragmentShader: /* glsl */ `
    uniform sampler2D tDiffuse;
    uniform float intensity;
    uniform float falloff;
    varying vec2 vUv;
    float luma(vec3 c) {
      return dot(c, vec3(0.2126, 0.7152, 0.0722));
    }
    void main() {
      vec4 color = texture2D(tDiffuse, vUv);
      vec3 refl = vec3(0.0);
      float wsum = 0.0;
      for (int i = 1; i <= 8; i++) {
        float t = float(i) / 8.0;
        vec2 uv = vUv + vec2(0.0, t * 0.12);
        if (uv.y > 1.0) break;
        float w = (1.0 - t) * falloff;
        refl += texture2D(tDiffuse, uv).rgb * w;
        wsum += w;
      }
      if (wsum > 0.0) refl /= wsum;
      float mask = smoothstep(0.85, 0.15, vUv.y) * (1.0 - smoothstep(0.2, 0.9, luma(color.rgb)));
      color.rgb = mix(color.rgb, color.rgb + refl * intensity, mask);
      gl_FragColor = color;
    }
  `,
}

export function createSSRPass(intensity = 0.28): ShaderPass {
  const pass = new ShaderPass(SSRShader)
  pass.uniforms.intensity!.value = intensity
  return pass
}
