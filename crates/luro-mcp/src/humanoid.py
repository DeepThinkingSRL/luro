"""Luro's Y-up, +Z forward biped. Tracks bake to ordinary editable glTF clips."""


def build_humanoid(assignments):
    scene = bpy.context.scene
    scene.render.fps = 30
    armature = bpy.data.armatures.new("Luro Humanoid")
    rig = bpy.data.objects.new("Character", armature)
    bpy.context.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    rig.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")

    def bone(name, parent, pos):
        joint = armature.edit_bones.new(name)
        joint.head = basis @ Vector(pos)
        # Parallel rest axes keep joint rotations in the recipe's local XYZ.
        joint.tail = joint.head + Vector((0, 0, 0.1))
        if parent:
            joint.parent = armature.edit_bones[parent]

    bone("Hips", None, (0, -0.15, 0))
    bone("Spine", "Hips", (0, -0.09, 0))
    bone("Head", "Spine", (0, 0.32, 0))
    # Face pivots use the part centres so helmets and masks can share the same rig.
    for label in ("Eye.L", "Eye.R", "Brow.L", "Brow.R", "Mouth"):
        face = next((p for p in parts if p["bone"] == label), None)
        if face:
            bone(label, "Head", tuple(face["position"]))
    bone("Scarf", "Spine", (0, 0.31, -0.22))
    bone("ScarfTip", "Scarf", (0.22, -0.10, -0.29))
    bone("Cape", "Spine", (0, 0.22, -0.20))
    for side, sign in [(".L", 1), (".R", -1)]:
        bone("UpperArm" + side, "Spine", (sign * 0.32, 0.21, 0))
        bone("Hand" + side, "UpperArm" + side, (sign * 0.39, -0.07, 0.02))
        bone("Thigh" + side, "Hips", (sign * 0.145, -0.17, 0))
        bone("Shin" + side, "Thigh" + side, (sign * 0.145, -0.46, 0))
        bone("Foot" + side, "Shin" + side, (sign * 0.145, -0.65, 0))
    bone("Blade", "Hand.R", (-0.408, -0.17, 0.056))
    bpy.ops.object.mode_set(mode="OBJECT")
    rig.select_set(False)

    # Preserve the separate, editable pieces and bind each rigid part to one joint.
    for item, joint in assignments:
        if item.data.users > 1:
            item.data = item.data.copy()
        item.select_set(True)
        bpy.context.view_layer.objects.active = item
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        group = item.vertex_groups.new(name=joint)
        group.add(list(range(len(item.data.vertices))), 1.0, "REPLACE")
        item.parent = rig
        item.modifiers.new("Luro Skin", "ARMATURE").object = rig
        item.select_set(False)

    bpy.context.view_layer.objects.active = rig
    rig.select_set(True)
    data = rig.animation_data_create()
    for name, length in [("Idle", 84), ("Walk", 24), ("Run", 16), ("Jump", 24),
                         ("Land", 6), ("Slash", 9), ("Backslash", 9), ("Finisher", 13),
                         ("Dodge", 7), ("Guard", 30), ("Hit", 8), ("Death", 23)]:
        action = bpy.data.actions.new(name)
        data.action = action
        # Author the curves at simulation-independent sample points.
        for frame in range(length + 1):
            t = frame / length
            theta = t * math.tau
            wave = math.sin(theta)
            pulse = math.sin(math.pi * t)
            lift = 0.0
            rot = {"UpperArm.R": (-8, 0, -10), "UpperArm.L": (-9, 0, 9),
                   "Blade": (24, -18, 0)}
            if name in ("Idle", "Guard"):
                lift = 0.010 * wave
                rot["Spine"] = (1.6 * wave, 2 * wave, 0)
                rot["Head"] = (-1.3 * wave, 5 * math.sin(theta - 0.6), 1.4 * wave)
                rot["UpperArm.L"] = (-9 - 4 * wave, 0, 9 + 2 * wave)
                if name == "Guard":
                    lift -= 0.065
                    rot.update({"UpperArm.L": (-63, -35, 0), "UpperArm.R": (-51, 27, -10),
                                "Blade": (20, 25, 0), "Spine": (15, -18, 0),
                                "Thigh.L": (-40, 0, 5), "Shin.L": (42, 0, 0)})
            elif name in ("Run", "Walk"):
                run = name == "Run"
                stride = 50 if run else 30
                lift = (0.076 if run else 0.032) * (wave * wave) - 0.014
                rot["Hips"] = (0, -7 * wave, 3 * math.cos(theta))
                rot["Spine"] = (15 if run else 6, 19 * wave, -4 * math.cos(theta))
                rot["Head"] = (-10 if run else -4, -10 * wave, 0)
                for side, sign in [(".L", 1), (".R", -1)]:
                    swing = sign * wave
                    recovery = max(0, sign * math.cos(theta))
                    knee = 8 + (79 if run else 47) * recovery
                    hip = -stride * swing - 0.48 * knee
                    rot["Thigh" + side] = (hip, 0, sign * 2)
                    rot["Shin" + side] = (knee, 0, 0)
                    rot["Foot" + side] = (-hip - knee + 23 * recovery, 0, 0)
                    rot["UpperArm" + side] = (stride * swing - 9, 0, sign * 13)
                    rot["Hand" + side] = (-24 if run else -12, 0, 0)
                rot["Blade"] = (39 + stride * wave * 0.62, -24, 0)
            elif name == "Jump":
                rot.update({"Thigh.L": (-68*pulse, 0, 7), "Shin.L": (61*pulse, 0, 0),
                            "Thigh.R": (-9*pulse, 0, -6), "Shin.R": (62*pulse, 0, 0),
                            "UpperArm.R": (-44*pulse, 0, -49*pulse), "UpperArm.L": (39*pulse, 0, 51*pulse),
                            "Spine": (14*pulse, 0, 0), "Head": (-11*pulse, 0, 0)})
            elif name in ("Land", "Dodge", "Hit", "Death"):
                effect = t*t*(3-2*t) if name == "Death" else pulse
                lift = -dict(Land=0.115, Dodge=0.17, Hit=0.06, Death=0.57)[name] * effect
                for side in [".L", ".R"]:
                    bend = dict(Land=39, Dodge=52, Hit=24, Death=84)[name] * effect
                    rot["Thigh" + side] = (-bend, 0, 0)
                    rot["Shin" + side] = (2*bend, 0, 0)
                    rot["Foot" + side] = (-bend, 0, 0)
                rot["Spine"] = (dict(Land=25, Dodge=48, Hit=-26, Death=66)[name]*effect, -11*effect, 0)
                rot["UpperArm.L"] = (33*effect, 0, 27*effect)
                rot["UpperArm.R"] = (36*effect, 0, -26*effect)
                rot["Head"] = (-16*effect if name == "Dodge" else 9*effect, 0, 0)
            else:
                # Wind-up, fast cut through the forward plane, then follow-through.
                direction = -1 if name == "Backslash" else 1
                arc = direction * (2 * min(1.0, max(0, (t-0.23)/0.38)) - 1)
                strong = name == "Finisher"
                lift = -0.082 * pulse
                rot.update({"Hips": (0, 18*arc*pulse, 0), "Spine": (14*pulse, 34*arc*pulse, 0),
                            "Head": (-9*pulse, -31*arc*pulse, 0),
                            "UpperArm.R": (-(112 if strong else 79)*pulse, 24*arc*pulse, -13),
                            "UpperArm.L": (35*pulse, 0, 24*pulse),
                            "Blade": (24+55*pulse, -18+27*arc*pulse, 0),
                            "Thigh.L": (-46*pulse, 0, 0), "Shin.L": (48*pulse, 0, 0)})
            wind = 42 if name in ("Run", "Dodge", "Jump") else 18 if name == "Walk" else 7
            rot["Scarf"] = (wind + 5*wave, 0, 5*math.cos(theta))
            rot["ScarfTip"] = (wind/2 + 11*math.sin(theta-0.9), 0, 5*wave)
            rot["Cape"] = (wind, 0, 3*wave)
            for joint in rig.pose.bones:
                xyz = rot.get(joint.name, (0, 0, 0))
                joint.rotation_mode = "QUATERNION"
                joint.rotation_quaternion = Euler(tuple(math.radians(a) for a in xyz), "XYZ").to_quaternion()
                joint.keyframe_insert("rotation_quaternion", frame=frame)
            hips = rig.pose.bones["Hips"]
            hips.location = (0, lift - 0.045, 0)
            hips.keyframe_insert("location", frame=frame)
        track = data.nla_tracks.new()
        track.name = name
        track.strips.new(name, 0, action)
        data.action = None
    scene.frame_start, scene.frame_end = 0, 84
    scene.frame_set(0)
    for track in data.nla_tracks:
        track.mute = track.name != "Idle"
