<!-- Decorative shelf of 3D primitives for the first-run screen. -->
<script lang="ts">
  import type { Snippet } from "svelte";
</script>

{#snippet figure()}
  <ellipse cx="80" cy="84" rx="25" ry="32" fill="url(#art-round)" />
  <path d="M69 110h22v18c20 6 42 12 48 36l5 36H16l5-36c6-24 28-30 48-36z" fill="url(#art-round)" />
  <path d="M69 112c6 6 16 6 22 0v10c-7 7-15 7-22 0z" fill="#000" fill-opacity=".22" />
{/snippet}
{#snippet sphere()}
  <ellipse cx="84" cy="163" rx="50" ry="9" fill="#000" fill-opacity=".3" />
  <circle cx="80" cy="112" r="50" fill="url(#art-round)" />
{/snippet}
{#snippet cube()}
  <ellipse cx="84" cy="160" rx="58" ry="10" fill="#000" fill-opacity=".28" />
  <path d="M80 58 126 82 80 106 34 82z" fill="#F4F1EC" />
  <path d="M34 82 80 106V160L34 136z" fill="#C9C4BC" />
  <path d="M126 82 80 106V160L126 136z" fill="#7E7A75" />
{/snippet}
{#snippet cone()}
  <ellipse cx="86" cy="160" rx="54" ry="10" fill="#000" fill-opacity=".3" />
  <path d="M80 50 126 150c0 16-92 16-92 0z" fill="url(#art-turned)" />
{/snippet}
{#snippet cylinder()}
  <ellipse cx="86" cy="158" rx="48" ry="10" fill="#000" fill-opacity=".3" />
  <path d="M42 72V146c0 18 76 18 76 0V72z" fill="url(#art-turned)" />
  <ellipse cx="80" cy="72" rx="38" ry="13" fill="#F4F1EC" />
{/snippet}

{#snippet tile(art: Snippet, from: string, to: string)}
  <svg viewBox="0 0 160 200" class="w-full shrink-0 rounded-md" style="background: linear-gradient({from}, {to})">{@render art()}</svg>
{/snippet}

<div aria-hidden="true" class="bg-sidebar flex w-[440px] shrink-0 gap-4 overflow-hidden px-4 max-[900px]:hidden">
  <svg class="absolute size-0">
    <defs>
      <radialGradient id="art-round" cx=".34" cy=".26" r=".8">
        <stop offset="0" stop-color="#F7F4EF" /><stop offset=".5" stop-color="#BDB7AE" /><stop offset="1" stop-color="#5C5853" />
      </radialGradient>
      <linearGradient id="art-turned">
        <stop offset="0" stop-color="#BDB7AE" /><stop offset=".3" stop-color="#F4F1EC" /><stop offset="1" stop-color="#5C5853" />
      </linearGradient>
    </defs>
  </svg>
  <div class="flex flex-1 flex-col gap-4 pt-14">
    {@render tile(figure, "#3E5C63", "#1B2B30")}
    {@render tile(cone, "#4C5A7A", "#1D2436")}
    {@render tile(sphere, "#6B4A58", "#2C1C25")}
    {@render tile(cube, "#7A6238", "#332712")}
  </div>
  <div class="flex flex-1 flex-col gap-4">
    {@render tile(cube, "#7A6238", "#332712")}
    {@render tile(sphere, "#6B4A58", "#2C1C25")}
    {@render tile(figure, "#3E5C63", "#1B2B30")}
    {@render tile(cylinder, "#4F6A4A", "#1E2A1C")}
  </div>
</div>
