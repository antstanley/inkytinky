<script lang="ts">
  import type { SearchItem } from 'okf-search-wasm';
  import {
    type DependencyGraph,
    type GraphDirection,
    type LayoutNode,
    layoutDependencyGraph,
  } from '#lib/graph/dependents.ts';
  import { GRAPH_DEPTH_MAX, GRAPH_DEPTH_MIN, SEARCH_DEBOUNCE_MS } from '#lib/limits.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';

  interface ParentRef {
    readonly path: string;
    readonly title: string;
  }

  interface Props {
    rootPath: string;
    graph: DependencyGraph | null;
    parentArticle?: ParentRef | null;
    depth: number;
    direction: GraphDirection;
    loading: boolean;
    hydrated: boolean;
    errorMessage: string | null;
    onSelectArticle: (path: string) => void;
    onDepthChange: (nextDepth: number) => void;
    onDirectionChange: (nextDirection: GraphDirection) => void;
  }

  let {
    rootPath,
    graph,
    parentArticle = null,
    depth,
    direction,
    loading,
    hydrated,
    errorMessage,
    onSelectArticle,
    onDepthChange,
    onDirectionChange,
  }: Props = $props();

  const SVG_WIDTH = 600;
  const SVG_HEIGHT = 580;
  const DEPTH_CHOICES = [1, 2, 3, 4] as const;
  const ZOOM_MIN = 0.55;
  const ZOOM_MAX = 2.8;

  // Interactive pan/zoom & focus state.
  let zoom = $state(1);
  let panX = $state(0);
  let panY = $state(0);
  let isPanning = $state(false);
  let pointerStart = $state<{ x: number; y: number; panX: number; panY: number } | null>(null);
  let didDrag = $state(false);
  let hoveredPath = $state<string | null>(null);
  let nodeListOpen = $state(true);

  // Quick article picker inside the sidebar.
  let pickerQuery = $state('');
  let pickerResults = $state<readonly SearchItem[]>([]);
  let pickerOpen = $state(false);
  let pickerBusy = $state(false);

  // Reset viewport smoothly whenever root article, depth, or direction changes.
  $effect(() => {
    void rootPath;
    void depth;
    void direction;
    zoom = 1;
    panX = 0;
    panY = 0;
    hoveredPath = null;
  });

  // Debounced search for the sidebar article picker.
  $effect(() => {
    const q = pickerQuery.trim();
    const ready = hydrated;
    if (q.length === 0 || !ready) {
      pickerResults = [];
      pickerBusy = false;
      return;
    }

    let cancelled = false;
    pickerBusy = true;
    const timer = setTimeout(() => {
      void (async () => {
        const res = await searchClient.search({
          query: q,
          intent: 'auto',
          filters: { entity_kinds: ['concept'] },
          limits: { limit: 8 },
        });
        if (cancelled) {
          return;
        }
        pickerBusy = false;
        if (res.ok) {
          const seen = new Set<string>();
          const deduped: SearchItem[] = [];
          for (const item of res.value.items) {
            if (!seen.has(item.relative_path)) {
              seen.add(item.relative_path);
              deduped.push(item);
            }
          }
          pickerResults = deduped;
        } else {
          pickerResults = [];
        }
      })();
    }, SEARCH_DEBOUNCE_MS);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  });

  let layout = $derived(
    graph !== null ? layoutDependencyGraph(graph, SVG_WIDTH, SVG_HEIGHT) : null,
  );

  function shortParentLabel(title: string, path: string): string {
    const base = title.trim().length > 0 ? title.trim() : (path.split('/').pop() ?? path);
    return base.length <= 20 ? base : `${base.slice(0, 19).trimEnd()}…`;
  }

  function deriveCollectionLabel(path: string): LayoutNode['collection'] {
    if (path.startsWith('notes/article/')) return 'article';
    if (path.startsWith('notes/papers/')) return 'papers';
    if (path.startsWith('notes/quantization/')) return 'quantization';
    if (path.startsWith('notes/github/')) return 'github';
    if (path.startsWith('notes/expanded/')) return 'expanded';
    if (path.startsWith('notes/web/')) return 'web';
    return 'root';
  }

  // Active parent to navigate back to: prefers the explicit navigation parent,
  // falling back to the document's direct 1-hop upstream parent from the citation graph.
  let resolvedParent = $derived.by((): { readonly path: string; readonly title: string } | null => {
    if (parentArticle !== null && parentArticle.path !== rootPath) {
      return parentArticle;
    }
    if (graph === null || graph.rootParents.length === 0) {
      return null;
    }
    const inGraph = new Set(graph.nodes.map((n) => n.path));
    const external = graph.rootParents.find((p) => !inGraph.has(p.path));
    const pick = external ?? graph.rootParents[0];
    return pick !== undefined && pick.path !== rootPath
      ? { path: pick.path, title: pick.title }
      : null;
  });

  // When the parent isn't already plotted on a ring in `layout.nodes`, draw it as a
  // dedicated parent node in the open top-left corner connected to the center root.
  let floatingParent = $derived.by(
    (): { readonly node: LayoutNode; readonly edgePathD: string } | null => {
      if (resolvedParent === null || layout === null) {
        return null;
      }
      if (layout.nodes.some((n) => n.path === resolvedParent.path)) {
        return null;
      }
      const rootNode = layout.nodes.find((n) => n.depth === 0);
      if (rootNode === undefined) {
        return null;
      }
      const px = 92;
      const py = 66;
      const radius = 9.5;
      const dx = px - rootNode.x;
      const dy = py - rootNode.y;
      const dist = Math.hypot(dx, dy) || 1;
      const ux = dx / dist;
      const uy = dy / dist;
      const sx = rootNode.x + ux * (rootNode.radius + 2);
      const sy = rootNode.y + uy * (rootNode.radius + 2);
      const ex = px - ux * (radius + 8);
      const ey = py - uy * (radius + 8);
      const bow = 20;
      const mx = (sx + ex) / 2 - uy * bow;
      const my = (sy + ey) / 2 + ux * bow;
      return {
        node: {
          path: resolvedParent.path,
          entityId: `parent:${resolvedParent.path}`,
          title: resolvedParent.title,
          collection: deriveCollectionLabel(resolvedParent.path),
          depth: -1,
          inDegree: 0,
          outDegree: 0,
          x: px,
          y: py,
          angle: Math.atan2(dy, dx),
          radius,
          shortLabel: shortParentLabel(resolvedParent.title, resolvedParent.path),
        },
        edgePathD: `M ${sx.toFixed(2)} ${sy.toFixed(2)} Q ${mx.toFixed(2)} ${my.toFixed(2)} ${ex.toFixed(2)} ${ey.toFixed(2)}`,
      };
    },
  );

  let activeNeighborSet = $derived.by(() => {
    if (hoveredPath === null || layout === null) {
      return null;
    }
    const set = new Set<string>([hoveredPath]);
    for (const edge of layout.edges) {
      if (edge.sourcePath === hoveredPath) {
        set.add(edge.targetPath);
      } else if (edge.targetPath === hoveredPath) {
        set.add(edge.sourcePath);
      }
    }
    if (floatingParent !== null) {
      if (hoveredPath === floatingParent.node.path) {
        set.add(rootPath);
      } else if (hoveredPath === rootPath) {
        set.add(floatingParent.node.path);
      }
    }
    return set;
  });

  let inspectedNode = $derived.by((): LayoutNode | null => {
    if (layout === null) {
      return null;
    }
    if (hoveredPath !== null) {
      if (floatingParent !== null && hoveredPath === floatingParent.node.path) {
        return floatingParent.node;
      }
      return layout.nodes.find((n) => n.path === hoveredPath) ?? null;
    }
    return layout.nodes.find((n) => n.depth === 0) ?? null;
  });

  let groupedByDepth = $derived.by(() => {
    if (graph === null) {
      return [] as Array<{ readonly depth: number; readonly nodes: readonly LayoutNode[] }>;
    }
    if (layout === null) {
      return [];
    }
    const groups = new Map<number, LayoutNode[]>();
    for (const node of layout.nodes) {
      if (node.depth === 0) {
        continue;
      }
      const list = groups.get(node.depth);
      if (list !== undefined) {
        list.push(node);
      } else {
        groups.set(node.depth, [node]);
      }
    }
    return [...groups.entries()]
      .sort(([a], [b]) => a - b)
      .map(([d, nodes]) => ({ depth: d, nodes }));
  });

  let depthOneCount = $derived(
    layout === null ? 0 : layout.nodes.filter((n) => n.depth === 1).length,
  );

  function depthColor(d: number): string {
    if (d < 0) {
      return 'var(--accent-gold)';
    }
    if (d === 0) {
      return 'var(--accent-bright)';
    }
    if (d === 1) {
      return 'var(--accent-primary)';
    }
    if (d === 2) {
      return 'var(--accent-parchment)';
    }
    if (d === 3) {
      return 'var(--status-verified)';
    }
    return 'var(--ink-secondary)';
  }

  function shouldShowLabel(node: LayoutNode): boolean {
    if (node.depth === 0 || hoveredPath === node.path || resolvedParent?.path === node.path) {
      return true;
    }
    if (activeNeighborSet !== null && activeNeighborSet.has(node.path)) {
      return true;
    }
    if (node.depth === 1 && depthOneCount <= 10) {
      return true;
    }
    return zoom >= 1.55 && node.depth <= 2;
  }

  function isEdgeHighlighted(sourcePath: string, targetPath: string): boolean {
    if (hoveredPath === null) {
      return false;
    }
    return sourcePath === hoveredPath || targetPath === hoveredPath;
  }

  function isEdgeDimmed(sourcePath: string, targetPath: string): boolean {
    if (hoveredPath === null) {
      return false;
    }
    return sourcePath !== hoveredPath && targetPath !== hoveredPath;
  }

  function isNodeDimmed(path: string): boolean {
    if (activeNeighborSet === null) {
      return false;
    }
    return !activeNeighborSet.has(path);
  }

  function adjustZoom(factor: number): void {
    const next = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Number((zoom * factor).toFixed(2))));
    zoom = next;
  }

  function resetView(): void {
    zoom = 1;
    panX = 0;
    panY = 0;
  }

  function handleCanvasPointerDown(event: PointerEvent): void {
    if (event.button !== 0) {
      return;
    }
    const target = event.target as Element | null;
    if (target?.closest('.graph-node') !== null) {
      return;
    }
    isPanning = true;
    didDrag = false;
    pointerStart = { x: event.clientX, y: event.clientY, panX, panY };
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
  }

  function handleCanvasPointerMove(event: PointerEvent): void {
    if (!isPanning || pointerStart === null) {
      return;
    }
    const dx = event.clientX - pointerStart.x;
    const dy = event.clientY - pointerStart.y;
    if (Math.hypot(dx, dy) > 4) {
      didDrag = true;
    }
    const svgEl = event.currentTarget as SVGSVGElement;
    const rect = svgEl.getBoundingClientRect();
    const scaleX = rect.width > 0 ? SVG_WIDTH / rect.width : 1;
    const scaleY = rect.height > 0 ? SVG_HEIGHT / rect.height : 1;
    panX = pointerStart.panX + (dx * scaleX) / zoom;
    panY = pointerStart.panY + (dy * scaleY) / zoom;
  }

  function handleCanvasPointerUp(event: PointerEvent): void {
    if (!isPanning) {
      return;
    }
    isPanning = false;
    pointerStart = null;
    try {
      (event.currentTarget as Element).releasePointerCapture(event.pointerId);
    } catch {
      // Ignore if pointer capture already released.
    }
  }

  function handleWheel(event: WheelEvent): void {
    event.preventDefault();
    const factor = event.deltaY < 0 ? 1.14 : 0.88;
    adjustZoom(factor);
  }

  function handleNodeSelect(path: string): void {
    if (didDrag) {
      didDrag = false;
      return;
    }
    pickerOpen = false;
    pickerQuery = '';
    onSelectArticle(path);
  }

  function handleNodeKeydown(event: KeyboardEvent, path: string): void {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onSelectArticle(path);
    }
  }

  function handlePickerChoose(path: string): void {
    pickerQuery = '';
    pickerResults = [];
    pickerOpen = false;
    onSelectArticle(path);
  }

  let viewportTransform = $derived(
    `translate(${SVG_WIDTH / 2} ${SVG_HEIGHT / 2}) scale(${zoom}) translate(${-SVG_WIDTH / 2 + panX} ${-SVG_HEIGHT / 2 + panY})`,
  );

  let dependentNodeCount = $derived(graph !== null ? Math.max(0, graph.nodes.length - 1) : 0);
</script>

<aside class="graph-sidebar" aria-label="Interactive dependents graph">
  <header class="sidebar-header">
    <div class="header-top">
      <p class="eyebrow"><span aria-hidden="true">├─ </span>DEPENDENTS GRAPH</p>
      {#if graph !== null}
        <span class="telemetry-pill" aria-live="polite">
          {graph.nodes.length} {graph.nodes.length === 1 ? 'node' : 'nodes'} · {graph.edges.length}
          {graph.edges.length === 1 ? 'edge' : 'edges'}
        </span>
      {/if}
    </div>

    <div class="picker-wrap">
      <label class="sr-only" for="graph-article-picker">Jump to article in graph</label>
      <input
        id="graph-article-picker"
        type="search"
        class="picker-input"
        bind:value={pickerQuery}
        placeholder="Jump to article…"
        autocomplete="off"
        onfocus={() => {
          pickerOpen = true;
        }}
        onkeydown={(e) => {
          if (e.key === 'Escape') {
            pickerOpen = false;
            pickerQuery = '';
          }
        }}
      />
      {#if pickerOpen && pickerQuery.trim().length > 0}
        <div class="picker-dropdown" role="region" aria-label="Article search results">
          {#if pickerBusy}
            <p class="picker-status">Searching corpus…</p>
          {:else if pickerResults.length === 0}
            <p class="picker-status">No matching indexed articles.</p>
          {:else}
            <ul class="picker-list">
              {#each pickerResults as item (item.relative_path)}
                <li>
                  <button
                    type="button"
                    class="picker-item"
                    onclick={() => handlePickerChoose(item.relative_path)}
                  >
                    <span class="picker-title">{item.title}</span>
                    <span class="picker-path">{item.relative_path}</span>
                  </button>
                </li>
              {/each}
            </ul>
          {/if}
        </div>
      {/if}
    </div>
  </header>

  <div class="controls-bar">
    <div class="control-group" role="group" aria-label="Graph traversal depth">
      <span class="control-label">Depth</span>
      <div class="segmented">
        {#each DEPTH_CHOICES as d (d)}
          {#if d >= GRAPH_DEPTH_MIN && d <= GRAPH_DEPTH_MAX}
            <button
              type="button"
              class="seg-btn"
              class:is-active={depth === d}
              aria-pressed={depth === d}
              onclick={() => onDepthChange(d)}
            >
              {d}
            </button>
          {/if}
        {/each}
      </div>
    </div>

    <div class="control-group" role="group" aria-label="Graph traversal direction">
      <span class="control-label">Mode</span>
      <div class="segmented">
        <button
          type="button"
          class="seg-btn"
          class:is-active={direction === 'dependents'}
          aria-pressed={direction === 'dependents'}
          onclick={() => onDirectionChange('dependents')}
        >
          Dependents
        </button>
        <button
          type="button"
          class="seg-btn"
          class:is-active={direction === 'references'}
          aria-pressed={direction === 'references'}
          onclick={() => onDirectionChange('references')}
        >
          Refs
        </button>
        <button
          type="button"
          class="seg-btn"
          class:is-active={direction === 'both'}
          aria-pressed={direction === 'both'}
          onclick={() => onDirectionChange('both')}
        >
          Both
        </button>
      </div>
    </div>
  </div>

  <div class="canvas-shell">
    <div class="zoom-toolbar" role="group" aria-label="Graph zoom controls">
      <button
        type="button"
        class="zoom-btn"
        aria-label="Zoom out"
        onclick={() => adjustZoom(0.84)}
      >
        −
      </button>
      <button
        type="button"
        class="zoom-btn zoom-fit"
        aria-label="Reset graph view"
        onclick={resetView}
      >
        {Math.round(zoom * 100)}%
      </button>
      <button
        type="button"
        class="zoom-btn"
        aria-label="Zoom in"
        onclick={() => adjustZoom(1.2)}
      >
        +
      </button>
    </div>

    {#if !hydrated}
      <div class="canvas-state" role="status" aria-live="polite">
        <p>Hydrating Stage 1 metadata shards for dependency graph…</p>
      </div>
    {:else if loading && layout === null}
      <div class="canvas-state" role="status" aria-live="polite">
        <p>Traversing dependents up to depth {depth}…</p>
      </div>
    {:else if errorMessage !== null}
      <div class="canvas-state is-warn" role="status">
        <p>{errorMessage}</p>
      </div>
    {:else if layout !== null && graph !== null}
      <svg
        class="graph-svg"
        class:is-panning={isPanning}
        viewBox="0 0 {layout.width} {layout.height}"
        role="group"
        aria-label="Interactive dependents graph for {rootPath} at depth {depth}"
        onpointerdown={handleCanvasPointerDown}
        onpointermove={handleCanvasPointerMove}
        onpointerup={handleCanvasPointerUp}
        onpointercancel={handleCanvasPointerUp}
        onwheel={handleWheel}
        ondblclick={resetView}
      >
        <defs>
          <pattern id="graph-microgrid" width="28" height="28" patternUnits="userSpaceOnUse">
            <path
              d="M 28 0 L 0 0 0 28"
              fill="none"
              stroke="var(--grid-line)"
              stroke-width="0.6"
              opacity="0.5"
            />
          </pattern>
          <marker
            id="graph-arrow"
            viewBox="0 0 10 10"
            refX="8"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--border-strong)" />
          </marker>
          <marker
            id="graph-arrow-active"
            viewBox="0 0 10 10"
            refX="8"
            refY="5"
            markerWidth="6.5"
            markerHeight="6.5"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--accent-bright)" />
          </marker>
        </defs>

        <rect width={layout.width} height={layout.height} fill="url(#graph-microgrid)" />

        <g transform={viewportTransform}>
          {#each layout.rings as ring (ring.depth)}
            <circle
              cx={layout.cx}
              cy={layout.cy}
              r={ring.radius}
              fill="none"
              stroke="var(--border-subtle)"
              stroke-width="1"
              stroke-dasharray="4 5"
            />
            <text
              x={layout.cx + 4}
              y={layout.cy - ring.radius + 12}
              class="ring-label"
              aria-hidden="true"
            >
              d{ring.depth}
            </text>
          {/each}

          <g class="edges-layer">
            {#if floatingParent !== null}
              {@const parentActive = isEdgeHighlighted(rootPath, floatingParent.node.path)}
              {@const parentDimmed = isEdgeDimmed(rootPath, floatingParent.node.path)}
              <path
                d={floatingParent.edgePathD}
                fill="none"
                class="graph-edge is-parent-edge"
                class:is-active={parentActive}
                class:is-dimmed={parentDimmed}
                marker-end={parentActive ? 'url(#graph-arrow-active)' : 'url(#graph-arrow)'}
              />
            {/if}
            {#each layout.edges as edge (edge.id)}
              {@const active = isEdgeHighlighted(edge.sourcePath, edge.targetPath)}
              {@const dimmed = isEdgeDimmed(edge.sourcePath, edge.targetPath)}
              <path
                d={edge.pathD}
                fill="none"
                class="graph-edge"
                class:is-active={active}
                class:is-dimmed={dimmed}
                class:is-link={edge.kind === 'links_to'}
                marker-end={active ? 'url(#graph-arrow-active)' : 'url(#graph-arrow)'}
              />
            {/each}
          </g>

          <g class="nodes-layer">
            {#if floatingParent !== null}
              {@const pNode = floatingParent.node}
              {@const pHovered = hoveredPath === pNode.path}
              {@const pDimmed = isNodeDimmed(pNode.path)}
              <g
                class="graph-node is-parent"
                class:is-hovered={pHovered}
                class:is-dimmed={pDimmed}
                role="button"
                tabindex="0"
                aria-label="Parent: {pNode.title} — go back to parent article"
                onmouseenter={() => {
                  hoveredPath = pNode.path;
                }}
                onmouseleave={() => {
                  if (hoveredPath === pNode.path) {
                    hoveredPath = null;
                  }
                }}
                onfocus={() => {
                  hoveredPath = pNode.path;
                }}
                onblur={() => {
                  if (hoveredPath === pNode.path) {
                    hoveredPath = null;
                  }
                }}
                onclick={() => handleNodeSelect(pNode.path)}
                onkeydown={(e) => handleNodeKeydown(e, pNode.path)}
              >
                <circle
                  cx={pNode.x}
                  cy={pNode.y}
                  r={pNode.radius + 5}
                  fill="none"
                  stroke={pHovered ? 'var(--focus-ring)' : 'var(--accent-gold)'}
                  stroke-width={pHovered ? 1.5 : 1.25}
                  stroke-dasharray="3 2"
                  opacity={pHovered ? 0.95 : 0.72}
                />
                <circle
                  cx={pNode.x}
                  cy={pNode.y}
                  r={pNode.radius}
                  fill="var(--accent-gold)"
                  stroke="var(--surface-canvas)"
                  stroke-width="2"
                />
                <text
                  x={pNode.x}
                  y={pNode.y + pNode.radius + 14}
                  text-anchor="middle"
                  class="node-label is-parent-label"
                >
                  ↑ {pNode.shortLabel}
                </text>
              </g>
            {/if}
            {#each layout.nodes as node (node.path)}
              {@const isRoot = node.depth === 0}
              {@const isParent = resolvedParent?.path === node.path}
              {@const isHovered = hoveredPath === node.path}
              {@const dimmed = isNodeDimmed(node.path)}
              <g
                class="graph-node"
                class:is-root={isRoot}
                class:is-parent={isParent}
                class:is-hovered={isHovered}
                class:is-dimmed={dimmed}
                role="button"
                tabindex="0"
                aria-label="{node.title} ({isRoot ? 'active article' : isParent ? 'parent article' : `depth ${node.depth}`}) — {isParent ? 'go back to parent article' : 'open article'}"
                onmouseenter={() => {
                  hoveredPath = node.path;
                }}
                onmouseleave={() => {
                  if (hoveredPath === node.path) {
                    hoveredPath = null;
                  }
                }}
                onfocus={() => {
                  hoveredPath = node.path;
                }}
                onblur={() => {
                  if (hoveredPath === node.path) {
                    hoveredPath = null;
                  }
                }}
                onclick={() => handleNodeSelect(node.path)}
                onkeydown={(e) => handleNodeKeydown(e, node.path)}
              >
                {#if isRoot || isParent || isHovered}
                  <circle
                    cx={node.x}
                    cy={node.y}
                    r={node.radius + 5}
                    fill="none"
                    stroke={isRoot
                      ? 'var(--accent-bright)'
                      : isParent
                        ? 'var(--accent-gold)'
                        : 'var(--focus-ring)'}
                    stroke-width={isRoot ? 1.5 : 1.25}
                    stroke-dasharray={isParent && !isRoot ? '3 2' : undefined}
                    opacity={isRoot ? 0.65 : 0.85}
                  />
                {/if}
                <circle
                  cx={node.x}
                  cy={node.y}
                  r={node.radius}
                  fill={isParent ? 'var(--accent-gold)' : depthColor(node.depth)}
                  stroke="var(--surface-canvas)"
                  stroke-width="2"
                />
                {#if shouldShowLabel(node)}
                  <text
                    x={node.x}
                    y={node.y + node.radius + 14}
                    text-anchor="middle"
                    class="node-label"
                    class:is-root-label={isRoot}
                    class:is-parent-label={isParent}
                  >
                    {isParent ? `↑ ${node.shortLabel}` : node.shortLabel}
                  </text>
                {/if}
              </g>
            {/each}
          </g>
        </g>
      </svg>

      {#if dependentNodeCount === 0}
        <div class="empty-hint" role="status">
          <span>
            {#if direction === 'dependents'}
              No indexed articles depend on this document.
            {:else if direction === 'references'}
              No indexed outgoing references from this document.
            {:else}
              No indexed graph edges attached to this document.
            {/if}
          </span>
          {#if direction === 'dependents' && graph.rootOutgoingCount > 0}
            <button
              type="button"
              class="hint-btn"
              onclick={() => onDirectionChange('references')}
            >
              Show {graph.rootOutgoingCount} outgoing {graph.rootOutgoingCount === 1 ? 'ref' : 'refs'} →
            </button>
          {:else if direction === 'references' && graph.rootIncomingCount > 0}
            <button
              type="button"
              class="hint-btn"
              onclick={() => onDirectionChange('dependents')}
            >
              Show {graph.rootIncomingCount} {graph.rootIncomingCount === 1 ? 'dependent' : 'dependents'} →
            </button>
          {/if}
        </div>
      {/if}

      {#if graph.truncated}
        <p class="truncation-note" role="status">
          Graph capped at {graph.nodes.length} nodes for readability. Lower depth to focus.
        </p>
      {/if}
    {/if}
  </div>

  {#if inspectedNode !== null}
    <div class="inspector-card" aria-live="polite">
      <div class="inspector-meta">
        <span class="depth-chip" style="border-color: {depthColor(inspectedNode.depth)}">
          {inspectedNode.depth < 0
            ? 'parent'
            : inspectedNode.depth === 0
              ? 'active'
              : `depth ${inspectedNode.depth}`}
        </span>
        <span class="collection-chip">{inspectedNode.collection}</span>
        {#if inspectedNode.depth >= 0}
          <span class="degree-chip">
            ← {inspectedNode.inDegree} · → {inspectedNode.outDegree}
          </span>
        {/if}
      </div>
      <p class="inspector-title">{inspectedNode.title}</p>
      <p class="inspector-path">{inspectedNode.path}</p>
      {#if inspectedNode.depth < 0}
        <button
          type="button"
          class="open-node-btn"
          onclick={() => handleNodeSelect(inspectedNode.path)}
        >
          ← Back to parent article
        </button>
      {:else if inspectedNode.depth > 0}
        <button
          type="button"
          class="open-node-btn"
          onclick={() => handleNodeSelect(inspectedNode.path)}
        >
          Open article &amp; inspect its dependents →
        </button>
      {/if}
    </div>
  {/if}

  <div class="legend-strip" aria-label="Depth ring legend">
    {#if resolvedParent !== null}
      <span class="legend-item"><span class="dot" style="background: var(--accent-gold)"></span>parent</span>
    {/if}
    <span class="legend-item"><span class="dot" style="background: var(--accent-bright)"></span>root</span>
    <span class="legend-item"><span class="dot" style="background: var(--accent-primary)"></span>d1</span>
    <span class="legend-item"><span class="dot" style="background: var(--accent-parchment)"></span>d2</span>
    <span class="legend-item"><span class="dot" style="background: var(--status-verified)"></span>d3</span>
    <span class="legend-item"><span class="dot" style="background: var(--ink-secondary)"></span>d4</span>
  </div>

  {#if groupedByDepth.length > 0}
    <section class="node-directory" aria-label="Graph nodes grouped by depth">
      <button
        type="button"
        class="directory-toggle"
        aria-expanded={nodeListOpen}
        onclick={() => {
          nodeListOpen = !nodeListOpen;
        }}
      >
        <span>
          {direction === 'dependents' ? 'Dependents' : direction === 'references' ? 'References' : 'Connected articles'}
          ({dependentNodeCount})
        </span>
        <span aria-hidden="true">{nodeListOpen ? '▾' : '▸'}</span>
      </button>

      {#if nodeListOpen}
        <div class="directory-body">
          {#each groupedByDepth as group (group.depth)}
            <div class="depth-group">
              <p class="depth-group-heading">
                <span class="dot" style="background: {depthColor(group.depth)}"></span>
                Depth {group.depth} ({group.nodes.length})
              </p>
              <ul class="node-list">
                {#each group.nodes as node (node.path)}
                  <li>
                    <button
                      type="button"
                      class="node-list-btn"
                      class:is-highlighted={hoveredPath === node.path}
                      onmouseenter={() => {
                        hoveredPath = node.path;
                      }}
                      onmouseleave={() => {
                        if (hoveredPath === node.path) {
                          hoveredPath = null;
                        }
                      }}
                      onclick={() => handleNodeSelect(node.path)}
                    >
                      <span class="node-list-title">{node.title}</span>
                      <span class="node-list-path">{node.path}</span>
                    </button>
                  </li>
                {/each}
              </ul>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</aside>

<style>
  .graph-sidebar {
    position: sticky;
    top: calc(var(--header-height) + 16px);
    max-height: calc(100vh - var(--header-height) - 32px);
    overflow-y: auto;
    scrollbar-gutter: stable;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding-bottom: 16px;
    min-width: 0;
  }

  .graph-sidebar > * {
    flex-shrink: 0;
  }

  .sidebar-header {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .header-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }

  .eyebrow {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    color: var(--accent-primary);
  }

  .telemetry-pill {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--ink-secondary);
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 2px 8px;
  }

  .picker-wrap {
    position: relative;
  }

  .picker-input {
    width: 100%;
    min-height: 36px;
    padding: 6px 10px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    font-size: 0.8125rem;
  }

  .picker-input::placeholder {
    color: var(--ink-muted);
  }

  .picker-dropdown {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    z-index: 30;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    max-height: 240px;
    overflow-y: auto;
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.45);
  }

  .picker-status {
    margin: 0;
    padding: 10px 12px;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-secondary);
  }

  .picker-list {
    margin: 0;
    padding: 4px;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .picker-item {
    width: 100%;
    text-align: left;
    padding: 7px 9px;
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    display: flex;
    flex-direction: column;
    gap: 2px;
    cursor: pointer;
  }

  .picker-item:hover {
    background-color: var(--surface-hover);
  }

  .picker-title {
    font-size: 0.8rem;
    font-weight: 600;
    color: var(--ink-primary);
  }

  .picker-path {
    font-size: 0.72rem;
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  .controls-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 10px;
  }

  .control-group {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .control-label {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-muted);
  }

  .segmented {
    display: inline-flex;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .seg-btn {
    min-height: 30px;
    padding: 3px 9px;
    background: transparent;
    border: 0;
    border-right: 1px solid var(--border-subtle);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-secondary);
    cursor: pointer;
    transition: background-color 120ms ease-out, color 120ms ease-out;
  }

  .seg-btn:last-child {
    border-right: 0;
  }

  .seg-btn:hover {
    background-color: var(--surface-hover);
    color: var(--ink-primary);
  }

  .seg-btn.is-active {
    background-color: var(--surface-elevated);
    color: var(--accent-bright);
    font-weight: 700;
  }

  .canvas-shell {
    position: relative;
    width: 100%;
    height: 400px;
    flex-shrink: 0;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .zoom-toolbar {
    position: absolute;
    top: 8px;
    right: 8px;
    z-index: 5;
    display: inline-flex;
    background-color: rgba(13, 19, 29, 0.9);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .zoom-btn {
    min-width: 28px;
    min-height: 28px;
    padding: 2px 7px;
    background: transparent;
    border: 0;
    border-right: 1px solid var(--border-subtle);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-primary);
    cursor: pointer;
  }

  .zoom-btn:last-child {
    border-right: 0;
  }

  .zoom-btn:hover {
    background-color: var(--surface-hover);
  }

  .zoom-fit {
    font-size: 0.7rem;
    color: var(--ink-secondary);
  }

  .graph-svg {
    display: block;
    width: 100%;
    height: 100%;
    cursor: grab;
    touch-action: none;
    user-select: none;
  }

  .graph-svg.is-panning {
    cursor: grabbing;
  }

  .ring-label {
    font-family: var(--font-mono);
    font-size: 10px;
    fill: var(--ink-muted);
    pointer-events: none;
  }

  .graph-edge {
    stroke: var(--border-strong);
    stroke-width: 1.35;
    opacity: 0.72;
    transition: opacity 120ms ease-out, stroke 120ms ease-out;
  }

  .graph-edge.is-link {
    stroke-dasharray: 4 3;
  }

  .graph-edge.is-parent-edge {
    stroke: var(--accent-gold);
    stroke-dasharray: 5 4;
    opacity: 0.72;
  }

  .graph-edge.is-active {
    stroke: var(--accent-bright);
    stroke-width: 2.1;
    opacity: 1;
  }

  .graph-edge.is-dimmed {
    opacity: 0.16;
  }

  .graph-node {
    cursor: pointer;
    transition: opacity 120ms ease-out;
  }

  .graph-node:focus-visible {
    outline: none;
  }

  .graph-node:focus-visible circle {
    stroke: var(--focus-ring);
    stroke-width: 2.5;
  }

  .graph-node.is-dimmed {
    opacity: 0.28;
  }

  .node-label {
    font-family: var(--font-mono);
    font-size: 10.5px;
    fill: var(--ink-primary);
    paint-order: stroke;
    stroke: var(--surface-canvas);
    stroke-width: 3.5px;
    stroke-linejoin: round;
    pointer-events: none;
  }

  .node-label.is-root-label {
    font-size: 11.5px;
    font-weight: 700;
    fill: var(--accent-bright);
  }

  .node-label.is-parent-label {
    font-weight: 600;
    fill: var(--accent-gold);
  }

  .canvas-state {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
    text-align: center;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-secondary);
  }

  .canvas-state.is-warn {
    color: var(--status-warning);
  }

  .empty-hint {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 4;
    padding: 10px 12px;
    background-color: rgba(13, 19, 29, 0.92);
    backdrop-filter: blur(4px);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-secondary);
  }

  .hint-btn {
    min-height: 30px;
    padding: 3px 10px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--accent-bright);
    cursor: pointer;
  }

  .hint-btn:hover {
    background-color: var(--surface-hover);
  }

  .truncation-note {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 4;
    margin: 0;
    padding: 7px 10px;
    background-color: rgba(13, 19, 29, 0.92);
    backdrop-filter: blur(4px);
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--status-warning);
  }

  .inspector-card {
    padding: 2px 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .inspector-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
  }

  .depth-chip,
  .collection-chip,
  .degree-chip {
    padding: 1px 6px;
    border-radius: var(--radius-sm);
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    color: var(--ink-secondary);
  }

  .collection-chip {
    color: var(--accent-parchment);
  }

  .inspector-title {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.84rem;
    font-weight: 600;
    color: var(--ink-primary);
    overflow-wrap: anywhere;
  }

  .inspector-path {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  .open-node-btn {
    align-self: flex-start;
    min-height: 32px;
    padding: 4px 10px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--accent-bright);
    cursor: pointer;
  }

  .open-node-btn:hover {
    background-color: var(--surface-hover);
  }

  .legend-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--ink-secondary);
    padding: 0 2px;
  }

  .legend-item {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 999px;
    display: inline-block;
    flex-shrink: 0;
  }

  .node-directory {
    display: flex;
    flex-direction: column;
  }

  .directory-toggle {
    width: 100%;
    min-height: 36px;
    padding: 6px 2px;
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: var(--font-mono);
    font-size: 0.76rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-primary);
    cursor: pointer;
  }

  .directory-toggle:hover {
    color: var(--accent-bright);
  }

  .directory-body {
    padding: 6px 0 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .depth-group {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .depth-group-heading {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 600;
    color: var(--ink-secondary);
  }

  .node-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .node-list-btn {
    width: 100%;
    text-align: left;
    padding: 6px 8px;
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    display: flex;
    flex-direction: column;
    gap: 2px;
    cursor: pointer;
    transition: background-color 120ms ease-out, border-color 120ms ease-out;
  }

  .node-list-btn:hover,
  .node-list-btn.is-highlighted {
    background-color: var(--surface-panel);
    border-color: var(--border-strong);
  }

  .node-list-title {
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--ink-primary);
    overflow-wrap: anywhere;
  }

  .node-list-path {
    font-family: var(--font-mono);
    font-size: 0.7rem;
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  @media (max-width: 959px) {
    .graph-sidebar {
      position: static;
      max-height: none;
    }

    .canvas-shell {
      height: 360px;
    }
  }
</style>
