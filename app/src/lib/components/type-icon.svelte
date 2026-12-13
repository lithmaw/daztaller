<script lang="ts">
  import UserRoundIcon from "@lucide/svelte/icons/user-round";
  import ShirtIcon from "@lucide/svelte/icons/shirt";
  import ScissorsIcon from "@lucide/svelte/icons/scissors";
  import PersonWalkingIcon from "@lucide/svelte/icons/person-walking";
  import DramaIcon from "@lucide/svelte/icons/drama";
  import SlidersHorizontalIcon from "@lucide/svelte/icons/sliders-horizontal";
  import BoneIcon from "@lucide/svelte/icons/bone";
  import GemIcon from "@lucide/svelte/icons/gem";
  import ImageIcon from "@lucide/svelte/icons/image";
  import AppleIcon from "@lucide/svelte/icons/apple";
  import MapPinIcon from "@lucide/svelte/icons/map-pin";
  import CarIcon from "@lucide/svelte/icons/car";
  import CatIcon from "@lucide/svelte/icons/cat";
  import SunsetIcon from "@lucide/svelte/icons/sunset";
  import CameraIcon from "@lucide/svelte/icons/camera";
  import FileCodeIcon from "@lucide/svelte/icons/file-code";
  import GlobeIcon from "@lucide/svelte/icons/globe";
  import PackageIcon from "@lucide/svelte/icons/package";

  /** The icon of a product type from TYPE_ORDER. Nothing for other tags, like a figure. */
  let { type }: { type: string } = $props();

  const ICONS: Record<string, typeof PackageIcon> = {
    Characters: UserRoundIcon,
    Clothing: ShirtIcon,
    Hair: ScissorsIcon,
    Poses: PersonWalkingIcon,
    Expressions: DramaIcon,
    Shapes: SlidersHorizontalIcon,
    Anatomy: BoneIcon,
    Accessories: GemIcon,
    Materials: ImageIcon,
    Props: AppleIcon,
    Environments: MapPinIcon,
    Vehicles: CarIcon,
    Animals: CatIcon,
    Lights: SunsetIcon,
    Cameras: CameraIcon,
    Scripts: FileCodeIcon,
    HDR: GlobeIcon,
    Other: PackageIcon,
  };
  let Icon = $derived(ICONS[type]);
</script>

{#if Icon}<Icon class="mr-0.5 size-3 shrink-0" strokeWidth={2.5} />{/if}
