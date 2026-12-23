'''Original offline LuRo humanoids. Blender 5.3, metres, -Y forward, Z up.'''
import bpy
from pathlib import Path
from math import sin, cos, pi, exp, copysign
from mathutils import Vector, Euler

OUT = Path(__file__).resolve().parents[2] / 'target' / 'humanoids'
OUT.mkdir(parents=True, exist_ok=True)
SIDES = ((1, '.L'), (-1, '.R'))
DIGITS = ('Index','Middle','Ring','Little','Thumb')
FRAMES = {'Idle':48,'Walk':24,'Run':16,'Act':48,'Fear':36}
PALETTES = {
    'mara':[(.53,.262,.159),(.32,.081,.068),(.035,.012,.009),(.096,.034,.015),(.027,.101,.102),(.394,.222,.089),(.037,.047,.061),(.09,.145,.085),(.69,.64,.56)],
    'elias':[(.315,.143,.082),(.19,.062,.043),(.018,.012,.009),(.095,.073,.054),(.195,.068,.027),(.25,.173,.098),(.034,.042,.045),(.105,.052,.018),(.62,.58,.49)],
    'hollow':[(.252,.284,.257),(.103,.054,.064),(.011,.014,.018),(.048,.056,.054),(.034,.038,.041),(.095,.066,.054),(.018,.021,.023),(.64,.71,.56),(.037,.044,.042)]}


def fingers(s):
    for i,(digit,length) in enumerate(zip(DIGITS,(.076,.083,.077,.061))):
        yield digit,[(s*(.26-.013*t*t),-.073+.02*i+(i-1.5)*.003*t,.787-length*t) for t in (0,.45,.76,1)]
    yield 'Thumb',[(s*x,y,z) for x,y,z in ((.25,-.068,.839),(.24,-.085,.814),(.235,-.094,.793),(.231,-.096,.775))]


def blend(*keys):
    def weights(z):
        for (low,a),(high,b) in zip(keys,keys[1:]):
            if z<=high:
                t=max(0,(z-low)/(high-low))
                return {a:1-t,b:t}
        return {keys[-1][1]:1}
    return weights


def rig():
    data=bpy.data.armatures.new('LuRoHuman')
    a=bpy.data.objects.new('LuRoHuman',data)
    bpy.context.collection.objects.link(a)
    bpy.context.view_layer.objects.active=a
    a.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT')
    def bone(name,head,tail,parent=None):
        b=data.edit_bones.new(name)
        b.head,b.tail=[(x,y,z-.85) for x,y,z in (head,tail)]
        if parent:
            b.parent=data.edit_bones[parent]
    names=('Hips','Spine','Chest','Neck','Head')
    heights=(.94,1.06,1.26,1.47,1.54,1.75)
    bone('Root',(0,0,0),(0,0,.2))
    for i,name in enumerate(names):
        bone(name,(0,0,heights[i]),(0,0,heights[i+1]),(('Root',)+names)[i])
    bone('Mouth',(0,-.09,1.585),(0,-.11,1.585),'Head')
    for s,side in SIDES:
        for name,z in [('Eye',1.633),('Brow',1.65)]:
            bone(name+side,(s*.031,-.08,z),(s*.031,-.10,z),'Head')
        for parts,points,parent in [(('UpperArm','Forearm','Hand'),[(.18,0,1.406),(.25,0,1.118),(.26,-.043,.865),(.26,-.043,.785)],'Chest'),(('Thigh','Shin','Foot'),[(.094,0,.945),(.095,-.015,.5),(.094,0,.09),(.094,-.17,.04)],'Hips')]:
            pts=[(s*x,y,z) for x,y,z in points]
            for i,part in enumerate(parts):
                bone(part+side,pts[i],pts[i+1],parts[i-1]+side if i else parent)
        for digit,pts in fingers(s):
            for i in (1,2,3):
                bone(f'{digit}{i}{side}',pts[i-1],pts[i],f'{digit}{i-1}{side}' if i>1 else 'Hand'+side)
    bpy.ops.object.mode_set(mode='OBJECT')
    assert len(a.pose.bones)==53
    return a


def build(a,name):
    vertices,faces,indices,groups=[],[],[],{}
    def add(group,p):
        i=len(vertices)
        vertices.append((p[0],p[1],p[2]-.85))
        weights=group(p[2]) if callable(group) else {group:1.}
        assert abs(sum(weights.values())-1)<1e-5
        for key,w in weights.items():
            if w>0:
                groups.setdefault(key,{})[i]=w
        return i
    def ring(group,mat,rows,n=24,warp=None):
        start=len(vertices)
        for z,x,y,rx,ry in rows:
            for i in range(n):
                t=2*pi*i/n
                p=x+rx*sin(t),y-ry*cos(t),z
                add(group,warp(*p,t) if warp else p)
        for j in range(len(rows)-1):
            b=start+j*n
            for i in range(n):
                k=(i+1)%n
                faces.append((b+i,b+k,b+n+k,b+n+i))
                indices.append(mat)
        for b,reverse in ((start,True),(start+(len(rows)-1)*n,False)):
            face=tuple(range(b,b+n))
            faces.append(face[::-1] if reverse else face)
            indices.append(mat)
    def ball(group,mat,x,y,z,rx,ry,rz,n=16):
        h=max(4,n//2)
        ring(group,mat,[(z-rz*cos(u),x,y,rx*sin(u),ry*sin(u)) for u in [pi*(k+.05)/(h+.1) for k in range(h+1)]],n)
    art(ring,ball,name)
    mesh=bpy.data.meshes.new(name)
    mesh.from_pydata(vertices,[],faces)
    mesh.update()
    for i,rgb in enumerate(PALETTES[name]+[(.006,.005,.007),(.95,.97,.97)]):
        m=bpy.data.materials.new(name+str(i))
        m.diffuse_color=(*rgb,1.)
        m.use_nodes=True
        node=m.node_tree.nodes.get('Principled BSDF')
        node.inputs['Base Color'].default_value=m.diffuse_color
        node.inputs['Roughness'].default_value=.28 if i in (7,8,10) else .65
        mesh.materials.append(m)
    mesh.polygons.foreach_set('material_index',indices)
    mesh.polygons.foreach_set('use_smooth',[True]*len(faces))
    ob=bpy.data.objects.new(name,mesh)
    bpy.context.collection.objects.link(ob)
    ob.parent=a
    for key,weights in groups.items():
        assert key in a.data.bones,key
        group=ob.vertex_groups.new(name=key)
        for i,w in weights.items():
            group.add([i],w,'REPLACE')
    ob.modifiers.new('Skin','ARMATURE').object=a
    ob.shape_key_add(name='Basis',from_mix=False)
    for shape in ('Blink','Smile','JawOpen'):
        key=ob.shape_key_add(name=shape,from_mix=False)
        for group in (('Eye.L','Eye.R') if shape=='Blink' else ('Mouth',)):
            for i in groups[group]:
                x,y,z=vertices[i]
                if shape=='Blink':
                    z+=.94*(.783-z)
                elif shape=='Smile':
                    z+=.008*min(1,abs(x)/.025)
                    x*=1.13
                else:
                    z-=.019*min(1,max(0,(.735-z)/.009))
                key.data[i].co=(x,y,z)
    return ob


def art(r,b,name):
    male,ghost=name=='elias',name=='hollow'
    H,M='Head','Mouth'
    def profile(group,mat,rows,n=32,warp=None):
        r(group,mat,[(z,0,y,w,d) for z,w,y,d in rows],n,warp)
    def face(x,y,z,t):
        def f(cx,cz,w,h):
            return exp(-((abs(x)-cx)/w)**2-((z-cz)/h)**2)
        y+=max(0,cos(t))*(.009*f(.031,1.633,.02,.011)-.007*f(.041,1.611,.021,.014)-.005*f(.03,1.65,.03,.01)-.004*f(0,1.585,.03,.013)-.003*f(0,1.56,.016,.009)+.005*ghost*f(.044,1.593,.016,.017))
        return x*(1+.075*male),y,z
    profile(H,0,[(1.542,.009,-.055,.008),(1.547,.024,-.048,.03),(1.555,.035,-.035,.052),(1.565,.043+.01*male,-.021,.064),(1.575,.05+.008*male,-.014,.07),(1.585,.054,-.01,.076),(1.597,.059,-.007,.079),(1.606,.064,-.003,.084),(1.614,.068,0,.086),(1.623,.069,.002,.087),(1.633,.068,.003,.087),(1.641,.068,.004,.089),(1.65,.069,.004,.091),(1.664,.07,.005,.092),(1.681,.071,.006,.09),(1.7,.069,.009,.084),(1.72,.06,.012,.071),(1.738,.043,.012,.05),(1.749,.001,.012,.001)],64,face)
    profile(H,0,[(1.599,.004,-.089,.003),(1.604,.012,-.093,.01),(1.61,.011,-.095,.014+.003*male),(1.616,.008,-.091,.012),(1.637,.007,-.083,.01),(1.651,.009,-.082,.006)])
    for s,side in SIDES:
        eye,brow='Eye'+side,'Brow'+side
        b(H,0,.069*s,.002,1.619,.012,.017,.031)
        b(H,1,.076*s,-.006,1.621,.005,.01,.019)
        b(H,0,.077*s,-.01,1.614,.005,.006,.012)
        b(H,0,.009*s,-.094,1.606,.007,.008,.005)
        b(H,9,.008*s,-.1,1.603,.004,.003,.0017)
        b(eye,8,.031*s,-.076,1.633,.015,.007,.006)
        b(eye,7,.031*s,-.082,1.633,.0056,.002,.0056)
        b(eye,9,.031*s,-.084,1.633,.0034,.001,.0037)
        b(eye,10,.031*s+.0016,-.085,1.635,.001,.0005,.001)
        for i in range(15):
            t=i/14
            v=sin(pi*t)
            x,y=s*(.016+.03*t),-.082+.01*t*t
            b(brow,2,x,y-.004,1.649+.005*v-.002*t,.0025,.002,(.001+.0015*(1-t))*(1+.4*male),8)
            b(eye,9,x,y,1.633+.005*v+.001*t,.002,.0013,.0008,8)
            b(H,1,x,y+.001,1.632-.005*v,.002,.001,.00065,8)
            b(M,1,s*t*.023,-.09+.008*t*t,1.587+.002*sin(2*pi*t),.0025,.003,.001+.0015*v,8)
            b(M,1,s*t*.023,-.09+.008*t*t,1.581+.003*t*t,.0025,.003,.001+.002*(1-t),8)
            if ghost:
                b(H,9,x,y+.0005,1.627-.01*v,.002,.002,.003,8)
        for i in range(22):
            t=i/21
            x=s*(.058+.019*sin(pi*t))
            z=1.611 if male else 1.48+.055*cos(7*t)-.103*ghost
            r(H,2 if i%4 else 3,[(z+.01*sin(13*i),x,.063-.105*t,.001,.001),(1.622,x,.063-.105*t,.006,.011),(1.68,x*.93,.064-.125*t,.008,.013),(1.715,x*.75,.045-.11*t,.011,.013),(1.746,x*.34,.02-.055*t,.01,.011)],10)
    b(M,9,0,-.087,1.585,.022,.004,.0025)
    profile(H,2,[(1.553,.025,.07,.022),(1.61,.061,.054,.05),(1.656,.074,.032,.072),(1.687,.076,.006,.098),(1.721,.067,.01,.086),(1.747,.047,.01,.06),(1.756,.001,.01,.001)],48)
    for i in range(32):
        t=i/31
        x,y=.14*(t-.5),-.094+.047*(2*t-1)**2
        r(H,3 if i%5==0 else 2,[((1.69+.004*sin(i) if male else 1.674+.018*t-.017*sin(pi*t)-.032*ghost*sin(i)**2),x,y,.001,.001),(1.693,x*.98,y,.007,.008),(1.72,x*.8-.012,y+.012,.008,.011),(1.746,x*.45-.015,y+.044,.009,.012),(1.756,x*.22,.009,.004,.006)],10)
    if male:
        for i in range(36):
            t=(i-17.5)/18
            b(H,2,t*.047,-.081+.03*t*t,1.557+.019*t*t,.004,.005,.009+.004*cos(i),8)
    profile('Neck',0,[(1.428,.069,.006,.065),(1.485,.048,.01,.049),(1.57,.045,.01,.046),(1.597,.046,.012,.044)])
    trunk=blend((1,'Hips'),(1.14,'Spine'),(1.31,'Chest'))
    w=.019*male
    def fold(x,y,z,t):
        return x*(1+.018*sin(13*t+z*6)),y+.002*sin(9*t+z*30),z+.003*cos(5*t)
    profile(trunk,4,[(.875,.177,0,.122),(.907,.18,0,.124),(.945,.172,0,.119),(1.01,.159,0,.106),(1.065,.139+w,0,.096),(1.1,.129+w,0,.091),(1.15,.134+w,0,.095),(1.22,.15+w,0,.105),(1.28,.166+w,-.01,.115),(1.335,.174+w,-.008,.115),(1.38,.213+w,0,.099),(1.406,.202+w,0,.085),(1.428,.16,0,.071),(1.455,.088,0,.061),(1.46,.048,0,.046)],48,fold)
    profile('Chest',6 if male else 5,[(1.427,.098,0,.075),(1.452,.077,0,.069),(1.48,.068,0,.064),(1.486,.055,0,.054)])
    profile('Hips',6,[(.819,.082,0,.057),(.854,.14,0,.085),(.896,.165,.006,.111),(.95,.161,0,.103),(.98,.145,0,.097)])
    profile('Hips',9,[(.919,.184,0,.129),(.949,.18,0,.124)])
    for z,y in [(1,-.111),(1.058,-.1),(1.113,-.095),(1.17,-.102),(1.23,-.11),(1.29,-.128),(1.35,-.125),(1.407,-.09)]:
        b(trunk,5,0,y,z,.006,.004,.006)
    if ghost:
        profile('Chest',6,[(1.32,.196,0,.13),(1.4,.231,0,.117),(1.47,.138,0,.105),(1.525,.089,.01,.09)],48,fold)
    for s,side in SIDES:
        U,F,D='UpperArm'+side,'Forearm'+side,'Hand'+side
        L,J,Q='Thigh'+side,'Shin'+side,'Foot'+side
        arm=blend((1.07,F),(1.16,U))
        r(arm,4,[(z,s*x,y,q,q*1.09) for z,x,y,q in [(.862,.26,-.043,.037),(.9,.26,-.04,.039),(.97,.257,-.029,.046),(1.04,.255,-.014,.055),(1.098,.25,0,.05),(1.12,.25,0,.056),(1.15,.242,0,.051),(1.23,.225,0,.059),(1.315,.204,0,.065),(1.38,.175,0,.065),(1.407,.159,0,.051),(1.422,.153,0,.016)]],28,fold)
        r(F,5,[(.86,s*.26,-.043,.039,.042),(.893,s*.26,-.04,.042,.045)])
        r(D,0,[(.777,s*.26,-.043,.014,.037),(.806,s*.26,-.043,.022,.044),(.838,s*.26,-.043,.02,.033),(.877,s*.26,-.043,.024,.03)])
        for digit,pts in fingers(s):
            weights=blend(*[(z,digit+str(i+1)+side) for i,(x,y,z) in reversed(list(enumerate(pts[:3])))])
            r(weights,0,[(z,x,y,.0095-i*.001,.0095-i*.001) for i,(x,y,z) in reversed(list(enumerate(pts)))],12)
            b(digit+'3'+side,0,*pts[-1],.0066,.0066,.0066,10)
        r(blend((.43,J),(.55,L),(.94,'Hips')),6,[(z,s*.094,y,q,q*1.15) for z,y,q in [(.128,0,.052),(.2,0,.054),(.29,.01,.061),(.363,.006,.068),(.441,-.008,.059),(.49,-.015,.062),(.515,-.014,.067),(.55,-.01,.061),(.625,0,.071),(.726,0,.081),(.815,0,.089),(.88,0,.09),(.943,0,.079)]],32,fold)
        r(Q,9,[(z,s*.094,y,x,d) for z,x,y,d in [(0,.055,-.058,.133),(.025,.058,-.058,.137),(.052,.055,-.057,.133),(.073,.053,-.044,.116),(.099,.05,-.017,.081),(.14,.053,0,.069),(.185,.059,0,.067)]])
        b(Q,9,s*.094,-.058,.008,.056,.134,.008)
        for i in range(4):
            b(Q,5,s*.094,-.108+.013*i,.079+.011*i,.037,.005,.003)


def pose(name,t):
    w=2*pi*t
    swing,twice,tremor=sin(w),cos(2*w),.015*sin(12*w)
    rotations,locations={},{}
    thigh=knee=lift=stride=arms=raise_arm=0
    lean=height=brow=mouth=head=eyes=0
    elbow,curl,spread=-.15,.3,.08
    if name=='Idle':
        height=.006*swing
        lean,head=.02*swing,-.02*swing
        raise_arm,curl=.03*swing,.3+.08*swing
        brow=.002*sin(w+.5)
    elif name=='Walk':
        stride,knee,lift,arms=.45,.1,.6,.4
        elbow,curl,height,lean=-.3,.35,-.02*twice,.05
        brow=.002*swing
    elif name=='Run':
        stride,knee,lift,arms=.8,.3,1.3,.7
        elbow,curl,height=-1.4,1.1,-.04*twice-.03
        lean,head,brow,mouth=.25,-.15,-.004,-.006
    elif name=='Act':
        height,curl,head=.005*swing,.1,.05*swing
        brow,mouth,eyes=.006,-.004*max(0,sin(4*w)),.1*swing
    elif name=='Fear':
        thigh,knee,height=-.48,.94,-.10+tremor/3
        lean,head=.26+tremor,-.34+tremor
        raise_arm,spread,elbow=-.82,.22,-1.28
        curl,brow=.08+4*tremor,.006
        mouth,eyes=-.006+tremor/5,.15*sin(3*w)
    for s,side in SIDES:
        q=swing*s
        upper=thigh-stride*q
        lower=knee+lift*max(0,s*cos(w))
        rotations['Thigh'+side]=(upper,0,0)
        rotations['Shin'+side]=(lower,0,0)
        rotations['Foot'+side]=(-.8*(upper+lower),0,0)
        rotations['UpperArm'+side]=(raise_arm+arms*q,-s*spread,0)
        rotations['Forearm'+side]=(elbow,0,0)
        rotations['Eye'+side]=(0,0,eyes)
        locations['Brow'+side]=(0,0,brow)
        for digit in DIGITS:
            for i in (1,2,3):
                rotations[f'{digit}{i}{side}']=(0,s*curl*(.6 if digit=='Thumb' else 1),0)
    rotations['Spine']=(lean,0,0)
    rotations['Chest']=(tremor if name=='Fear' else 0,0,-.25*stride*swing)
    rotations['Head']=(head,0,.1*stride*swing+(.28*swing if name=='Act' else 0))
    locations['Hips']=(0,0,height)
    locations['Mouth']=(0,0,mouth)
    if name=='Act':
        amount=.5-.5*cos(w)
        rotations['UpperArm.R']=(-.65*amount,.4*amount,0)
        rotations['Forearm.R']=(-.15-1.15*amount,0,.2*amount)
    return rotations,locations


def animate(a):
    scene=bpy.context.scene
    scene.render.fps=24
    scene.frame_start=0
    scene.frame_end=max(FRAMES.values())
    ad=a.animation_data_create()
    for name,length in FRAMES.items():
        action=bpy.data.actions.new(name)
        action.use_fake_user=True
        slot=action.slots.new('OBJECT',a.name)
        ad.action=action
        ad.action_slot=slot
        action.use_frame_range=True
        action.frame_start=0
        action.frame_end=length
        for frame in range(0,length+1,2):
            rotations,locations=pose(name,frame/length)
            for pb in a.pose.bones:
                matrix=pb.bone.matrix_local.to_3x3()
                inverse=matrix.inverted()
                rotation=Euler(rotations.get(pb.name,(0,0,0)))
                pb.rotation_mode='QUATERNION'
                pb.rotation_quaternion=(inverse @ rotation.to_matrix() @ matrix).to_quaternion()
                pb.location=inverse @ Vector(locations.get(pb.name,(0,0,0)))
                pb.keyframe_insert('rotation_quaternion',frame=frame,group=pb.name)
                pb.keyframe_insert('location',frame=frame,group=pb.name)
    ad.action=bpy.data.actions['Idle']
    ad.action_slot=ad.action.slots[0]
    scene.frame_set(0)


def generate(name):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    a=rig()
    ob=build(a,name)
    animate(a)
    bpy.context.view_layer.objects.active=a
    bpy.ops.wm.save_as_mainfile(filepath=str(OUT/(name+'.blend')))
    result=bpy.ops.export_scene.gltf(filepath=str(OUT/(name+'.glb')),export_format='GLB',export_animations=True,export_animation_mode='ACTIONS',export_force_sampling=True,export_skins=True,export_morph=True,export_yup=True)
    assert 'FINISHED' in result
    print(name,len(ob.data.vertices),'vertices',len(a.data.bones),'joints')


if __name__=='__main__':
    for character in PALETTES:
        generate(character)
