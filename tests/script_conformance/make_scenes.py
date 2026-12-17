"""Writes each conformance scenario's `scene.ron` (run after changing one).

    python tests/script_conformance/make_scenes.py
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))


def scripted(name, script, position=(0.0, 0.0, 0.0), **attrs):
    e = at.Entity(name).add(at.Transform(position=position))
    e.script = script
    for k, v in attrs.items():
        e.attributes[k] = v
    return e


def plain(name, position=(0.0, 0.0, 0.0)):
    return at.Entity(name).add(at.Transform(position=position))


def scenes():
    s = at.Scene()
    player = plain("Player")
    player.attributes["hp"] = 100
    s.add(player)
    for i in range(4):
        s.add(scripted(f"Drone {i + 1}", "drone.py", (float(i), 0.0, -3.0)))
    yield "deferred_writes", s

    s = at.Scene()
    s.add(scripted("Mover", "mover.py"))
    s.add(scripted("Slider", "slider.py"))
    yield "transform", s

    s = at.Scene()
    s.add(scripted("Box", "box.py", int=41, text="there", flag=False, gone=1,
                   start_vec=(4.0, 5.0, 6.0)))
    yield "attributes", s

    s = at.Scene()
    s.add(scripted("Cam", "camera.py", (0.0, 2.0, 10.0))
          .add(at.Camera3D(position=(0.0, 2.0, 10.0), target=(0.0, 0.0, 0.0), fov=60.0)))
    s.add(plain("Target", (4.0, 0.0, 0.0)))
    yield "camera", s

    s = at.Scene()
    s.add(scripted("Cam", "aim.py", (0.0, 1.0, 10.0))
          .add(at.Camera3D(position=(0.0, 1.0, 10.0), target=(0.0, 1.0, 0.0), fov=60.0)))
    for name, x, z in (("Left", -3.0, 0.0), ("Middle", 0.4, 0.0), ("Right", 4.0, 0.0),
                       ("Hidden", -0.6, -6.0)):
        s.add(plain(name, (x, 1.0, z)).add(at.Collider3D.cuboid(0.6, 1.8, 0.6)))
    s.add(plain("Wall", (-0.6, 1.0, -4.0)).add(at.Collider3D.cuboid(2.0, 3.0, 0.2)))
    yield "camera_targeting", s

    s = at.Scene()
    s.add(plain("Wall", (0.0, 1.0, -5.0)).add(at.Collider3D.cuboid(1.0, 1.0, 1.0)))
    s.add(scripted("Shooter", "shooter.py", (0.0, 1.0, 0.0)))
    yield "raycast", s

    s = at.Scene()
    s.add(at.Entity("Physics").add(at.PhysicsSettings(layers=["Pickups"])))
    s.add(plain("Wall", (0.0, 1.0, -5.0)).add(at.Collider3D.cuboid(1.0, 1.0, 1.0)))
    s.add(plain("Coin", (3.0, 1.0, 0.0)).add(at.Collider3D.ball(0.25).layer("Pickups")))
    s.add(plain("Zone", (-3.0, 1.0, 0.0)).add(at.Collider3D.cuboid(2.0, 2.0, 2.0).sensor(True)))
    s.add(plain("Block2D", (20.0, 0.0, 0.0)).add(at.Collider2D.cuboid(1.0, 1.0)))
    s.add(plain("Ball2D", (24.0, 0.0, 0.0)).add(at.Collider2D.ball(0.5)))
    s.add(scripted("Prober", "prober.py", (0.0, 1.0, 0.0)))
    yield "shape_queries", s

    s = at.Scene()
    s.add(plain("Ground", (0.0, -0.5, 0.0)).add(at.Collider3D.cuboid(40.0, 1.0, 10.0)))

    def character(name, script, position):
        return (scripted(name, script, position)
                .add(at.RigidBody.kinematic_position())
                .add(at.Collider3D.capsule(0.4, 0.3))
                .add(at.CharacterController(snap_to_ground=0.2))
                .add(at.CharacterVelocity((0.0, 0.0, 0.0))))

    s.add(character("Hero", "hero.py", (0.0, 1.0, 0.0)))
    s.add(plain("Fan", (0.0, 1.5, 0.0)).add(at.Collider3D.cuboid(4.0, 3.0, 4.0).sensor(True))
          .add(at.ForceZone.directional((1.0, 0.0, 0.0), 3.0)))
    s.add(character("Jumper", "jumper.py", (10.0, 1.0, 0.0)))
    s.add(plain("Pad", (10.0, 0.5, 0.0)).add(at.Collider3D.cuboid(2.0, 1.0, 2.0).sensor(True))
          .add(at.ForceZone.impulse((0.0, 1.0, 0.0), 8.0)))
    s.add(plain("Belt", (-10.0, -0.4, 0.0))
          .add(at.Collider3D.cuboid(4.0, 1.0, 2.0).surface_speed((2.0, 0.0, 0.0))))
    yield "force_zones", s

    s = at.Scene()
    s.add(plain("Ground", (0.0, -0.5, 0.0)).add(at.Collider3D.cuboid(100.0, 1.0, 100.0)))
    s.add(scripted("Kart", "driver.py", (0.0, 0.7, 0.0))
          .add(at.RigidBody.dynamic())
          .add(at.Collider3D.cuboid(1.2, 0.4, 2.0))
          .add(at.Vehicle.four_wheels(track=1.2, length=1.8, drop=0.3, radius=0.3)))
    yield "vehicles", s

    s = at.Scene()
    s.add(plain("Ground", (0.0, -0.5, 0.0)).add(at.Collider3D.cuboid(40.0, 1.0, 10.0)))
    s.add(scripted("Walker", "walker.py", (0.0, 1.0, 0.0))
          .add(at.RigidBody.kinematic_position())
          .add(at.Collider3D.capsule(0.4, 0.3))
          .add(at.CharacterController(snap_to_ground=0.2))
          .add(at.CharacterMotor()))
    s.add(plain("Floor", (0.0, 19.5, 0.0)).add(at.Collider2D.cuboid(40.0, 1.0)))
    s.add(scripted("Runner", "runner.py", (0.0, 21.0, 0.0))
          .add(at.RigidBody.kinematic_position())
          .add(at.Collider2D.capsule(0.4, 0.3))
          .add(at.CharacterController(snap_to_ground=0.2))
          .add(at.CharacterMotor.platformer()))
    s.add(scripted("Watcher", "watcher.py", (0.0, 5.0, 5.0)))
    yield "character_motor", s

    s = at.Scene()
    s.add(plain("Dummy").add(at.Collider3D.cuboid(0.1, 2.0, 2.0)))
    s.add(scripted("Fist", "fist.py", (-5.0, 0.0, 0.0))
          .add(at.HitVolume.sphere(0.1, name="jab")))
    s.add(scripted("Watcher", "watcher.py", (0.0, 5.0, 0.0)))
    yield "hit_volumes", s

    s = at.Scene()
    s.add(plain("Wall", (0.0, 1.0, 0.0)).add(at.Collider3D.cuboid(0.04, 4.0, 4.0)))
    s.add(scripted("Gun", "gun.py", (-10.0, 1.0, 0.0)))
    s.add(scripted("Watcher", "watcher.py", (0.0, 5.0, 3.0)))
    yield "projectiles", s

    s = at.Scene()
    s.add(plain("Ground", (0.0, -0.5, 0.0)).add(at.Collider3D.cuboid(20.0, 1.0, 20.0)))
    s.add(plain("Ball", (0.0, 10.0, 0.0)).add(at.RigidBody.dynamic())
          .add(at.Collider3D.ball(0.5)))
    s.add(scripted("Keeper", "keeper.py"))
    yield "snapshots", s

    s = at.Scene()
    s.add(scripted("Doomed", "doomed.py", (2.0, 0.0, 0.0)))
    s.add(scripted("Watcher", "watcher.py"))
    yield "scene", s

    s = at.Scene()
    s.add(scripted("Probe", "probe.py"))
    yield "input", s

    s = at.Scene()
    s.add(scripted("Door", "door.py", score=0, ticks=0))
    s.add(scripted("Coin", "coin.py", (2.0, 0.0, 0.0)))
    yield "tweens", s

    s = at.Scene()
    s.add(scripted("Spawner", "spawner.py"))
    yield "spawn", s

    s = at.Scene()
    s.add(scripted("Talker", "talker.py"))
    yield "net", s

    s = at.Scene()
    s.add(scripted("Owner", "owner.py"))
    s.add(plain("Lamp").add(at.NetworkObject(attributes=["lit"])))
    yield "net_objects", s

    s = at.Scene()
    s.add(scripted("Recorder", "recorder.py"))
    yield "replays", s

    s = at.Scene()
    lift = scripted("Lift", "lift.py", floor=0.0)
    lift.add(at.Animation("lift", clip_files=["anims/lift.clip.ron", "anims/sink.clip.ron"]))
    s.add(lift)
    s.add(plain("Lamp", (3.0, 0.0, 0.0)))
    s.add(plain("Cam", (0.0, 2.0, 10.0))
          .add(at.Camera3D(position=(0.0, 2.0, 10.0), target=(0.0, 0.0, 0.0), fov=60.0))
          .add(at.Animation("zoom", clip_files=["anims/zoom.clip.ron"])))
    yield "keyframes", s

    s = at.Scene()
    s.add(scripted("World", "world.py"))
    s.add(plain("Lift", (0.0, 0.0, 0.0))
          .add(at.Animation("rise", clip_files=["anims/rise.clip.ron"])))
    s.add(scripted("Hero", "hero.py", (3.0, 0.0, 0.0))
          .add(at.Animation("rise", clip_files=["anims/rise.clip.ron"])))
    yield "time_scale", s

    s = at.Scene()
    s.add(plain("Floor", (0.0, -0.5, 0.0)).add(at.Collider3D.cuboid(40.0, 1.0, 40.0)))
    # A 1 m box of density 1 (1 kg) floating without gravity of its own, so
    # a push changes its velocity by exactly impulse / 1; and a falling ball.
    s.add(plain("Crate", (0.0, 10.0, 0.0)).add(at.RigidBody("dynamic", gravity_scale=0.0))
          .add(at.Collider3D.cuboid(1.0, 1.0, 1.0)))
    s.add(plain("Ball", (6.0, 20.0, 0.0)).add(at.RigidBody.dynamic())
          .add(at.Collider3D.ball(0.5)))
    s.add(scripted("Probe", "probe.py"))
    yield "physics_bodies", s

    s = at.Scene()
    # Unit boxes, sized by their entities' scale (as meshes are).
    s.add(at.Entity("Floor").add(at.Transform(position=(0.0, -0.5, 0.0), scale=(20.0, 1.0, 20.0)))
          .add(at.Collider3D.cuboid(1.0, 1.0, 1.0)))
    s.add(at.Entity("Block").add(at.Transform(position=(5.0, 0.0, 0.0)))
          .add(at.RigidBody.kinematic_position())
          .add(at.Collider3D.cuboid(1.0, 1.0, 1.0).offset(0.0, 0.5, 0.0)))
    s.add(scripted("Probe", "probe.py"))
    yield "scaled_colliders", s


def clips():
    """The keyframe clips scenarios play: (scenario, path, clip)."""
    lift = (at.Clip(looping=False)
            .key("transform.position", 0.0, (0, 0, 0))
            .key("transform.position", 1.0, (0, 2, 0))
            .key("transform.rotation", 0.0, (0, 0, 0), ease="smooth")
            .key("transform.rotation", 1.0, (0, 90, 0))
            .key("attributes.floor", 0.0, 0.0, ease="out_cubic")
            .key("attributes.floor", 1.0, 3.0)
            .key("transform.scale", 0.0, (1, 1, 1), ease="out_quad", target="Lamp")
            .key("transform.scale", 1.0, (2, 2, 2), target="Lamp")
            .event(1.0, "arrived"))
    yield "keyframes", "anims/lift.clip.ron", lift
    yield "keyframes", "anims/sink.clip.ron", at.Clip(length=1.0).key("transform.position", 0.0, (0, -1, 0))
    zoom = (at.Clip(looping=False)
            .key("camera.fov", 0.0, 60.0, ease="in_out_sine")
            .key("camera.fov", 1.0, 90.0))
    yield "keyframes", "anims/zoom.clip.ron", zoom
    rise = (at.Clip(looping=False)
            .key("transform.position", 0.0, (0, 0, 0))
            .key("transform.position", 1.0, (0, 2, 0)))
    yield "time_scale", "anims/rise.clip.ron", rise


def prefabs():
    """The prefab files scenarios spawn: (scenario, path, entities)."""
    coin = scripted("Coin", "coin.py", (0.0, 0.5, 0.0), value=1, kind="coin")
    yield "spawn", "prefabs/coin.prefab", [coin]
    yield "spawn", "prefabs/pair.prefab", [plain("Left"), plain("Right", (1.0, 0.0, 0.0))]
    buddy = plain("Buddy").add(at.NetworkObject(authority="owner", max_speed=5.0))
    yield "net_objects", "prefabs/buddy.prefab", [buddy]
    bolt = plain("Bolt").add(at.Projectile(120, name="bolt"))
    yield "projectiles", "prefabs/bolt.prefab", [bolt]


if __name__ == "__main__":
    for name, scene in scenes():
        scene.save(os.path.join(HERE, name, "scene.ron"))
        print("wrote", name)
    for name, path, entities in prefabs():
        at.Prefab(entities).save(os.path.join(HERE, name, path))
        print("wrote", name, path)
    for name, path, clip in clips():
        clip.save(os.path.join(HERE, name, path))
        print("wrote", name, path)
