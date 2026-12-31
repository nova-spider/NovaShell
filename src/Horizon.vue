<script setup lang="ts">
// Theme-adaptive geometric tech backdrop (aurora mesh + precision dot grid + network topology).
// Driven entirely by CSS variables so it switches instantaneously with light / dark / system themes.
const nodes = [
  { x: 642, y: 46, r: 3.5 },
  { x: 728, y: 34, r: 4.5 },
  { x: 806, y: 66, r: 3.5 },
  { x: 690, y: 102, r: 5 },
  { x: 774, y: 124, r: 4 },
  { x: 842, y: 148, r: 3 },
  { x: 616, y: 142, r: 3 },
]
const links: [number, number][] = [
  [0, 1],
  [1, 2],
  [0, 3],
  [1, 3],
  [2, 4],
  [3, 4],
  [4, 5],
  [3, 6],
]
</script>
<template>
  <div class="horizon" aria-hidden="true">
    <div class="aurora aurora-a" />
    <div class="aurora aurora-b" />
    <div class="aurora aurora-c" />
    <svg class="mesh" viewBox="0 0 900 220" preserveAspectRatio="xMaxYMid slice">
      <defs>
        <pattern id="nova-dots" width="24" height="24" patternUnits="userSpaceOnUse">
          <circle cx="1.5" cy="1.5" r="1.15" class="dot" />
        </pattern>
        <linearGradient id="nova-fade" x1="0" y1="0" x2="1" y2="0">
          <stop offset="0%" stop-color="white" stop-opacity="0.08" />
          <stop offset="48%" stop-color="white" stop-opacity="0.45" />
          <stop offset="100%" stop-color="white" stop-opacity="0.95" />
        </linearGradient>
        <mask id="nova-grid-mask">
          <rect width="900" height="220" fill="url(#nova-fade)" />
        </mask>
      </defs>

      <!-- Precision dot matrix fading softly toward the left -->
      <rect width="900" height="220" fill="url(#nova-dots)" mask="url(#nova-grid-mask)" />

      <!-- Orbital arcs -->
      <g class="arcs" fill="none">
        <circle cx="745" cy="108" r="126" stroke-dasharray="4 6" />
        <circle cx="745" cy="108" r="188" />
        <circle cx="745" cy="108" r="68" />
      </g>

      <!-- Subtle topology links -->
      <g class="links">
        <line
          v-for="([a, b], i) in links"
          :key="i"
          :x1="nodes[a].x"
          :y1="nodes[a].y"
          :x2="nodes[b].x"
          :y2="nodes[b].y"
        />
      </g>

      <!-- Network nodes -->
      <g class="nodes">
        <g v-for="(n, i) in nodes" :key="i">
          <circle :cx="n.x" :cy="n.y" :r="n.r * 2.4" class="node-halo" />
          <circle :cx="n.x" :cy="n.y" :r="n.r" class="node-core" />
        </g>
      </g>
    </svg>
  </div>
</template>
<style scoped>
.horizon {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
  z-index: 0;
}
.aurora {
  position: absolute;
  border-radius: 50%;
  transition: background 0.25s, opacity 0.25s;
}
.aurora-a {
  width: 360px;
  height: 220px;
  right: -40px;
  top: -70px;
  background: var(--hero-aurora-a);
}
.aurora-b {
  width: 320px;
  height: 220px;
  right: 180px;
  bottom: -100px;
  background: var(--hero-aurora-b);
}
.aurora-c {
  width: 260px;
  height: 180px;
  left: -40px;
  top: -80px;
  background: var(--hero-aurora-c);
}
.mesh {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.dot {
  fill: var(--hero-dot);
}
.arcs circle {
  stroke: var(--hero-arc);
  stroke-width: 1;
}
.links line {
  stroke: var(--hero-link);
  stroke-width: 1.1;
}
.node-halo {
  fill: var(--hero-halo);
}
.node-core {
  fill: var(--hero-node);
}
</style>
