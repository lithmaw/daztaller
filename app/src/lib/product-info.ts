// Works out where a product lives in the library and what it is, from its folder paths and name.

/** The product's main folders, best one first: one per figure and category, e.g. "People\Genesis 9\Poses\Pack". */
export function productFolders(name: string, folders: string[]): string[] {
  const groups = new Map<string, string[][]>();
  for (const f of folders) {
    const parts = f.split("\\");
    const key = parts.slice(0, parts[0].toLowerCase() === "people" ? 3 : 1).join("\\").toLowerCase();
    groups.set(key, [...(groups.get(key) ?? []), parts]);
  }
  return [...groups]
    .map(([key, paths]) => {
      // Some products put their main file right in "Characters" and the rest in their own folder. Show their own folder.
      const own = paths.filter((p) => p.length > key.split("\\").length);
      const [first, ...rest] = own.length ? own : paths;
      let n = first.length;
      for (const p of rest) while (first.slice(0, n).join("\\").toLowerCase() !== p.slice(0, n).join("\\").toLowerCase()) n--;
      // A product called "... Poses" belongs in Poses first, even if its props fill more folders. The stem also matches "Pose".
      const named = name.toLowerCase().includes(key.split("\\").at(-1)!.slice(0, 4));
      return { path: first.slice(0, n).join("\\"), size: own.length, named };
    })
    .sort((a, b) => Number(b.named) - Number(a.named) || b.size - a.size || b.path.localeCompare(a.path, undefined, { numeric: true }))
    .map((g) => g.path);
}

/** "People\Genesis 9\Poses\Pack" gives ["Genesis 9", "Poses", "Pack"]. */
export const pathParts = (folder: string) => folder.replace(/^People\\(?=.)/i, "").split("\\");

// In the order the filters show them. The first match in a path decides.
const TYPES: [string, RegExp][] = [
  ["Characters", /^charac/i],
  ["Clothing", /^(clothing|clothes|wardrobe|wearables?( presets)?|outfits?)$/i],
  ["Hair", /^hairs?$/i],
  ["Poses", /^(poses?|pose presets|animations?|aniblocks)$/i],
  ["Expressions", /^expressions?$/i],
  ["Shapes", /^(shapes?|shaping|morphs?)$/i],
  ["Anatomy", /^(anatomy|geo shells)$/i],
  ["Accessories", /^accessor(y|ies)$/i],
  ["Materials", /^(materials?|shaders?|shader presets)$/i],
  ["Props", /^props?$/i],
  ["Environments", /^(environments?|architecture|scenes?|scene builder|scene subsets)$/i],
  ["Vehicles", /^vehicles?$/i],
  ["Animals", /^animals?$/i],
  ["Lights", /^(lights?|light presets|render presets|render settings)$/i],
  ["Cameras", /^(cameras?|camera presets)$/i],
  ["Scripts", /^scripts?$/i],
];
// Kinds that the folders often don't show.
const NAMED: [string, RegExp][] = [
  ["Environments", /\benvironments?\b/i],
  ["HDR", /\bhdr(i|is)?\b/i],
  ["Scripts", /\bscripts?\b/i],
];
export const TYPE_ORDER = [...TYPES.map(([t]) => t), "HDR", "Other"];

// "Genesis 8 Female", "G8.1F" and "Genesis 9" style names.
function figuresIn(text: string): string[] {
  return [...text.matchAll(/\b(?:genesis ?|g)([1-9])(?:\.1)? ?(females?|males?|[fm])?\b/gi)].map(([, n, sex]) =>
    n === "9" || !sex ? `Genesis ${n}` : `Genesis ${n} ${/^f/i.test(sex) ? "Female" : "Male"}`,
  );
}

export function productTags(name: string, folders: string[]): { figures: string[]; types: string[] } {
  const paths = productFolders(name, folders).map(pathParts);
  const inFolders = paths.flatMap((p) => figuresIn(p.join("\\")));
  const types = new Set<string>();
  for (const path of paths) {
    const hit = path.map((part) => TYPES.find(([, re]) => re.test(part))?.[0]).find(Boolean);
    if (hit) types.add(hit);
  }
  for (const [type, re] of NAMED) if (re.test(name) || paths.some((p) => p.some((part) => re.test(part)))) types.add(type);
  return {
    figures: [...new Set(inFolders.length ? inFolders : figuresIn(name))].sort(),
    types: types.size ? TYPE_ORDER.filter((t) => types.has(t)) : ["Other"],
  };
}
