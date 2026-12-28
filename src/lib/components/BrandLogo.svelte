<script lang="ts">
	interface Props {
		size?: number;
		showWordmark?: boolean;
	}

	let { size = 28, showWordmark = true }: Props = $props();
</script>

<span class="inline-flex items-center gap-2.5 select-none">
	<svg
		xmlns="http://www.w3.org/2000/svg"
		viewBox="0 0 512 512"
		width={size}
		height={size}
		fill="none"
		class="shrink-0"
		aria-hidden="true"
	>
		<defs>
			<linearGradient id="rv-mark-bg" x1="256" y1="0" x2="256" y2="512" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#1E1E24" />
				<stop offset="100%" stop-color="#09090C" />
			</linearGradient>
			<linearGradient id="rv-mark-ring" x1="112" y1="104" x2="404" y2="408" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="65%" stop-color="#D4D4D8" />
				<stop offset="100%" stop-color="#71717A" />
			</linearGradient>
		</defs>
		<rect x="14" y="14" width="484" height="484" rx="112" fill="url(#rv-mark-bg)" />
		<rect x="18" y="18" width="476" height="476" rx="108" stroke="#FFFFFF" stroke-opacity="0.16" stroke-width="10" />
		<path
			d="M 358.8 153.2 A 145.4 145.4 0 1 0 358.8 358.8"
			stroke="url(#rv-mark-ring)"
			stroke-width="38"
			stroke-linecap="round"
		/>
		<rect x="158" y="212" width="18" height="88" rx="9" fill="#00D4FF" />
		<path
			d="M 218 184 C 218 175.5 227.3 170.3 234.6 174.7 L 352.4 246.7 C 359.3 250.9 359.3 261.1 352.4 265.3 L 234.6 337.3 C 227.3 341.7 218 336.5 218 328 Z"
			fill="#FFFFFF"
		/>
	</svg>

	{#if showWordmark}
		<span class="text-lg font-bold tracking-tight text-white leading-none">
			ROM<span class="font-normal text-zinc-400">Vault</span>
		</span>
	{/if}
</span>
