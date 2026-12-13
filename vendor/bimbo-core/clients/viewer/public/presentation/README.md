# Presentation assets

These files are served locally with the viewer. They stay separate from the BIM document.

## Material maps and skies

The following textures come from [Poly Haven under CC0](https://polyhaven.com/license). The files are the local versions prepared for Kulman's facade visualization. JPEGs contain 1K diffuse colors or OpenGL normal maps (the `-n.jpg` suffix). The two environment maps were converted from 2K HDRIs into Babylon.js RGBD WebP cube faces at 512 pixels per face. BIMbo reads the base level and uses Three.js for filtering.

- [Brick Wall 11](https://polyhaven.com/a/brick_wall_11) by Rob Tuytel
- [Exterior Wall Cladding 03](https://polyhaven.com/a/exterior_wall_cladding_03), [Concrete Pavement 02](https://polyhaven.com/a/concrete_pavement_02) and [Grass Ground](https://polyhaven.com/a/grass_ground) by Charlotte Baglioni
- [Evening Road 01](https://polyhaven.com/a/evening_road_01) by Sergej Majboroda
- [Belfast Sunset](https://polyhaven.com/a/belfast_sunset) by Dimitrios Savva and Greg Zaal

## Khamovniki, Moscow

[Download the local map database](./khamovniki.json) · [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright) · [Open Database License 1.0](https://opendatacommons.org/licenses/odbl/1-0/).

`khamovniki.json` is an adapted OSM extract distributed here in machine-readable form under ODbL 1.0. It is separate from the CC0 imagery and application source. The data timestamp is 2026-12-12 21:10:06 UTC. The [VK Maps Overpass endpoint](https://maps.vk.com/osm/tools/overpass/api/interpreter) supplied the data. The extract retains OSM IDs, kinds, coordinates or inline way geometry and a subset of descriptive tags. The scene generates illustrative landscaping, window patterns and missing heights at runtime.

```overpass
[out:json][timeout:18][bbox:55.7338,37.5701,55.7388,37.5791];
(
  way["building"];
  way["highway"];
  way["landuse"];
  way["natural"];
  way["leisure"];
  node["natural"="tree"];
);
out geom;
```
