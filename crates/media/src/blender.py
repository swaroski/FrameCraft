# Builds a FrameCraft world in Blender. Called as: blender -b --factory-startup --python blender.py -- job.json
import bpy, json, math, sys
import numpy as np
from mathutils import Matrix, Vector

job = json.load(open(sys.argv[sys.argv.index("--") + 1]))
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
# FrameCraft is Y-up, Blender is Z-up.
C = Matrix(((1, 0, 0, 0), (0, 0, -1, 0), (0, 1, 0, 0), (0, 0, 0, 1)))
v = lambda p: Vector((p[0], -p[2], p[1]))

def material(m):
    x = bpy.data.materials.new(m["name"]); x.use_nodes = True
    n = x.node_tree.nodes; b = n["Principled BSDF"]; L = x.node_tree.links
    b.inputs["Base Color"].default_value = (*m["color"], 1)
    b.inputs["Roughness"].default_value = m["roughness"]; b.inputs["Metallic"].default_value = m["metal"]
    b.inputs["Coat Weight"].default_value = m["coat"]; b.inputs["Transmission Weight"].default_value = m["glass"]; b.inputs["IOR"].default_value = m["ior"]
    b.inputs["Emission Color"].default_value = (*m["emissionColor"], 1); b.inputs["Emission Strength"].default_value = m["emission"]
    if m["pattern"] in ("checker", "noise", "marble", "wood", "bricks"):
        t = n.new({"checker": "ShaderNodeTexChecker", "bricks": "ShaderNodeTexBrick", "wood": "ShaderNodeTexWave"}.get(m["pattern"], "ShaderNodeTexNoise"))
        c = n.new("ShaderNodeTexCoord"); L.new(c.outputs["Object"], t.inputs["Vector"]); t.inputs["Scale"].default_value = 2 / m["scale"]
        if m["pattern"] in ("checker", "bricks"):
            t.inputs["Color1"].default_value = (*m["color"], 1); t.inputs["Color2"].default_value = (*m["color2"], 1); L.new(t.outputs["Color"], b.inputs["Base Color"])
        else:
            if m["pattern"] == "wood": t.inputs["Distortion"].default_value = 6
            r = n.new("ShaderNodeValToRGB"); r.color_ramp.elements[0].color = (*m["color2"], 1); r.color_ramp.elements[1].color = (*m["color"], 1)
            r.color_ramp.elements[0].position = 0.35; r.color_ramp.elements[1].position = 0.65
            L.new(t.outputs[0], r.inputs[0]); L.new(r.outputs[0], b.inputs["Base Color"])
    return x

mats = {m["name"]: material(m) for m in job["materials"]}

def mesh(o):
    k, s = o["shape"], o["size"]; ops = bpy.ops.mesh
    if k == "sphere": ops.primitive_uv_sphere_add(segments=96, ring_count=48, radius=s[0])
    elif k == "ellipsoid": ops.primitive_uv_sphere_add(segments=96, ring_count=48, radius=1); bpy.context.object.scale = (s[0], s[2], s[1])
    elif k == "box": ops.primitive_cube_add(size=2); bpy.context.object.scale = (s[0], s[2], s[1])
    elif k == "cylinder": ops.primitive_cylinder_add(vertices=128, radius=s[0], depth=2 * s[1])
    elif k == "hexPrism": ops.primitive_cylinder_add(vertices=6, radius=s[0] * 1.1547, depth=2 * s[1])
    elif k == "cone": ops.primitive_cone_add(vertices=128, radius1=s[0], depth=2 * s[1])
    elif k == "torus": ops.primitive_torus_add(major_radius=s[0], minor_radius=s[1], major_segments=128, minor_segments=48)
    elif k == "plane": ops.primitive_plane_add(size=400)
    elif k == "capsule":
        ops.primitive_uv_sphere_add(segments=96, ring_count=48, radius=s[0])
        for q in bpy.context.object.data.vertices: q.co.z += s[1] if q.co.z > 0 else -s[1]
    elif k == "lathe":
        me = bpy.data.meshes.new("lathe"); n = 128; P = o["profile"]
        vs = [(r * math.cos(a), r * math.sin(a), h) for r, h in P for a in (2 * math.pi * i / n for i in range(n))]
        fs = [(j * n + i, j * n + (i + 1) % n, (j + 1) * n + (i + 1) % n, (j + 1) * n + i) for j in range(len(P) - 1) for i in range(n)]
        me.from_pydata(vs, [], fs); ob = bpy.data.objects.new("lathe", me); sc.collection.objects.link(ob); bpy.context.view_layer.objects.active = ob
    elif k == "mesh":
        co = np.fromfile(o["mesh"], "<f4").reshape(-1, 3); vs, ix = np.unique(co, axis=0, return_inverse=True)
        me = bpy.data.meshes.new("mesh"); me.from_pydata(vs.tolist(), [], ix.reshape(-1, 3).tolist()); me.validate(); ob = bpy.data.objects.new("mesh", me); sc.collection.objects.link(ob); bpy.context.view_layer.objects.active = ob
        ob.select_set(True); bpy.ops.object.shade_smooth_by_angle(angle=math.radians(40)); return ob
    elif k == "extrude":
        cu = bpy.data.curves.new("text", "FONT"); cu.body = o["text"]; cu.align_x = cu.align_y = "CENTER"; cu.extrude = s[2]; cu.bevel_depth = o["round"]
        if o.get("font"): cu.font = bpy.data.fonts.load(o["font"])
        ob = bpy.data.objects.new("text", cu); sc.collection.objects.link(ob); bpy.context.view_layer.objects.active = ob; bpy.context.view_layer.update()
        f = min(2 * s[0] / max(ob.dimensions.x, 1e-6), 2 * s[1] / max(ob.dimensions.y, 1e-6)); ob.scale = (f, f, 1)
        # Text is drawn in Blender's XY plane; stand it up.
        ob["stand"] = True
    else: sys.exit("FRAMECRAFT: Blender adapter does not support the solid '%s'" % k)
    ob = bpy.context.view_layer.objects.active
    if ob.type == "MESH":
        for p in ob.data.polygons: p.use_smooth = k not in ("box", "plane", "hexPrism")
        if o["round"] > 0 or k in ("cylinder", "cone"):
            b = ob.modifiers.new("b", "BEVEL"); b.width = max(o["round"], 0.004); b.segments = 5; b.limit_method = "ANGLE"
            if k == "cylinder" or k == "cone": ob.data.polygons.foreach_set("use_smooth", [len(p.vertices) == 4 for p in ob.data.polygons])
    return ob

obs = []
for o in job["objects"]:
    ob = mesh(o); base = ob.scale.copy(); base_m = Matrix.Diagonal((*base, 1))
    if ob.get("stand"): base_m = Matrix.Rotation(math.pi / 2, 4, "X") @ base_m
    if o["material"] in mats: ob.data.materials.append(mats[o["material"]])
    obs.append((ob, base_m))
lights = []
for l in job["lights"]:
    d = bpy.data.lights.new("l", {"point": "POINT", "area": "AREA", "spot": "SPOT"}[l["kind"]]); d.color = l["color"]
    if l["kind"] == "area": d.shape = "SQUARE"; d.size = 2 * l["size"]
    else: d.shadow_soft_size = 0.3 * l["size"]
    if l["kind"] == "spot": d.spot_size = math.radians(2 * l["angle"])
    ob = bpy.data.objects.new("l", d); sc.collection.objects.link(ob); lights.append(ob)
w = bpy.data.worlds.new("w"); sc.world = w; w.use_nodes = True; N = w.node_tree
g = N.nodes.new("ShaderNodeTexCoord"); s = N.nodes.new("ShaderNodeSeparateXYZ"); r = N.nodes.new("ShaderNodeValToRGB"); m = N.nodes.new("ShaderNodeMapRange")
N.links.new(g.outputs["Generated"], s.inputs[0]); m.inputs[1].default_value = -1; N.links.new(s.outputs["Z"], m.inputs[0]); N.links.new(m.outputs[0], r.inputs[0]); N.links.new(r.outputs[0], N.nodes["Background"].inputs[0])
e = r.color_ramp.elements; e[0].position = 0.42; e[0].color = (*job["sky"]["ground"], 1); e[1].position = 1; e[1].color = (*job["sky"]["top"], 1); h = e.new(0.5); h.color = (*job["sky"]["horizon"], 1)
N.nodes["Background"].inputs[1].default_value = job["sky"]["ambient"]
if job["sky"]["sun"] > 0:
    d = bpy.data.lights.new("sun", "SUN"); d.energy = job["sky"]["sun"] * 3.14; d.color = job["sky"]["sunColor"]; d.angle = 0.02
    ob = bpy.data.objects.new("sun", d); sc.collection.objects.link(ob); ob.rotation_mode = "QUATERNION"; ob.rotation_quaternion = v(job["sky"]["dir"]).to_track_quat("Z", "Y")
cam = bpy.data.cameras.new("c"); co = bpy.data.objects.new("c", cam); sc.collection.objects.link(co); sc.camera = co; cam.sensor_fit = "VERTICAL"

def apply(f):
    c = f["camera"]; p, t = v(c["pos"]), v(c["target"]); q = (p - t).to_track_quat("Z", "Y")
    co.matrix_world = Matrix.Translation(p) @ q.to_matrix().to_4x4() @ Matrix.Rotation(-math.radians(c["roll"]), 4, "Z")
    cam.angle_y = math.radians(c["fov"]); cam.dof.use_dof = c["aperture"] > 0
    if c["aperture"] > 0: cam.dof.focus_distance = c["focus"]; cam.dof.aperture_fstop = max(cam.lens / 1000 / (2 * c["aperture"]), 0.05)
    for (ob, b), o in zip(obs, f["objects"]):
        rx, ry, rz = (math.radians(a) for a in o["rot"])
        R = Matrix.Rotation(ry, 4, "Y") @ Matrix.Rotation(rx, 4, "X") @ Matrix.Rotation(rz, 4, "Z")
        ob.matrix_world = Matrix.Translation(v(o["pos"])) @ C @ R @ C.inverted() @ Matrix.Scale(o["scale"], 4) @ b
    for ob, l in zip(lights, f["lights"]):
        p, t = v(l["pos"]), v(l["target"]); ob.matrix_world = Matrix.Translation(p) @ (p - t).to_track_quat("Z", "Y").to_matrix().to_4x4()
        ob.data.energy = l["intensity"] * 4 * math.pi * (1 if ob.data.type != "AREA" else 0.25)

sc.render.resolution_x, sc.render.resolution_y = job["width"], job["height"]; sc.render.resolution_percentage = 100
sc.render.film_transparent = job["transparent"]; sc.render.image_settings.file_format = "PNG"; sc.render.image_settings.color_mode = "RGBA"; sc.render.image_settings.compression = 15
sc.view_settings.view_transform = "AgX"; sc.view_settings.exposure = job["exposure"]
if job["engine"] == "cycles":
    sc.render.engine = "CYCLES"; sc.cycles.samples = job["samples"]; sc.cycles.use_denoising = True; sc.cycles.seed = job["seed"]; sc.render.use_persistent_data = True
    pr = bpy.context.preferences.addons["cycles"].preferences
    for kind in ("OPTIX", "CUDA", "HIP", "METAL", "ONEAPI"):
        try: pr.compute_device_type = kind; pr.get_devices()
        except Exception: continue
        if any(d.type == kind for d in pr.devices):
            for d in pr.devices: d.use = d.type == kind
            sc.cycles.device = "GPU"; break
else:
    sc.render.engine = "BLENDER_EEVEE_NEXT"; sc.eevee.taa_render_samples = job["samples"]; sc.eevee.use_raytracing = True
for i, f in enumerate(job["frames"]):
    apply(f); sc.render.filepath = "%s/%05d.png" % (job["out"], i); bpy.ops.render.render(write_still=True); print("FRAME", i, flush=True)
