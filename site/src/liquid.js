/** Shader code shared by the molten core in the hero and the band behind the dashboard. */
export const FLOW = /* glsl */ `
  // Folding space over itself a few times gives slow, oily currents.
  vec2 fold(vec2 p, float t) {
    for (float i = 1.0; i < 6.0; i++) {
      p.x += 0.62 / i * cos(i * 1.7 * p.y + t * 0.9 + i);
      p.y += 0.62 / i * cos(i * 1.4 * p.x - t * 0.7 + i * 2.0);
    }
    return p;
  }
  float height(vec2 p, float t) {
    vec2 q = fold(p, t);
    return 0.5 + 0.5 * sin(q.x + q.y);
  }
  // The colours steel passes through as it heats.
  vec3 steel(float h, vec3 straw, vec3 bronze, vec3 purple, vec3 blue) {
    vec3 c = mix(straw, bronze, smoothstep(0.02, 0.34, h));
    c = mix(c, purple, smoothstep(0.34, 0.66, h));
    return mix(c, blue, smoothstep(0.66, 0.98, h));
  }
`
