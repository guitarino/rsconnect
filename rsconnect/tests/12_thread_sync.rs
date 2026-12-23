//! Sharing one reactive object across three threads: the graph and its effects
//! stay on the writer thread that owns them, while every change is converted
//! into an inert `Scene` snapshot and broadcast over mpsc channels. Each
//! consumer thread rebuilds a local reactive mirror from the snapshots it
//! receives and runs its own effects against it. The scenario is a CAD
//! application: the writer edits the scene's object list (the user adds,
//! moves, and removes objects) and renders its UI listing, the renderer draws
//! the 3D view, and the collision checker keeps objects from overlapping.
//! `Observe` plus `Into<Scene>` produce the snapshot on the writer side;
//! `InertSync::sync_from` applies it to each local mirror.

use rsconnect::{InertSync, Observe, effect, untrack};
use rsconnect_macros::reactive;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

const CLEARANCE: f32 = 2.0;

#[derive(Clone)]
struct Part {
    name: String,
    position: [f32; 3],
}

fn distance_between(first: &Part, second: &Part) -> f32 {
    let dx = first.position[0] - second.position[0];
    let dy = first.position[1] - second.position[1];
    let dz = first.position[2] - second.position[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

#[derive(Clone)]
#[reactive(scene)]
struct Scene {
    title: String,
    parts: Vec<Part>,
}

#[test]
fn three_threads_share_one_scene_through_inert_snapshots() {
    let (renderer_tx, renderer_rx): (mpsc::Sender<Scene>, mpsc::Receiver<Scene>) = mpsc::channel();
    let (collision_tx, collision_rx): (mpsc::Sender<Scene>, mpsc::Receiver<Scene>) =
        mpsc::channel();

    let ui_log = Arc::new(Mutex::new(Vec::new()));
    let render_log = Arc::new(Mutex::new(Vec::new()));
    let overlap_log = Arc::new(Mutex::new(Vec::new()));

    let writer = thread::spawn({
        let ui_log = ui_log.clone();
        move || {
            let mut scene = scene::Reactive::new(Scene {
                title: "Workshop".to_string(),
                parts: Vec::new(),
            });

            let ui_effect = effect({
                let scene = scene.clone();
                move || {
                    let title = scene.get_title();
                    let parts = scene.get_parts();
                    let listed: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
                    ui_log.lock().unwrap().push(format!(
                        "{} lists [{}]",
                        *title,
                        listed.join(", ")
                    ));
                }
            });

            let sync_effect = effect({
                let scene = scene.clone();
                move || {
                    scene.observe_all();
                    untrack(|| {
                        let snapshot: Scene = (&scene).into();
                        renderer_tx
                            .send(snapshot.clone())
                            .expect("the renderer thread is running");
                        collision_tx
                            .send(snapshot)
                            .expect("the collision thread is running");
                    });
                }
            });

            scene.change_parts(|parts| {
                parts.push(Part {
                    name: "cube".to_string(),
                    position: [0.0, 0.0, 0.0],
                });
            });
            scene.change_parts(|parts| {
                parts.push(Part {
                    name: "sphere".to_string(),
                    position: [10.0, 0.0, 0.0],
                });
            });
            scene.change_parts(|parts| {
                parts[1].position = [1.0, 0.0, 0.0];
            });
            scene.change_parts(|parts| {
                parts.retain(|part| part.name != "cube");
            });

            ui_effect.dispose();
            sync_effect.dispose();
        }
    });

    let renderer = thread::spawn({
        let render_log = render_log.clone();
        move || {
            let snapshot = renderer_rx
                .recv()
                .expect("the writer broadcasts an initial scene");
            let mut mirror = scene::Reactive::new(snapshot);

            let render_effect = effect({
                let mirror = mirror.clone();
                move || {
                    let parts = mirror.get_parts();
                    let rendered: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
                    render_log
                        .lock()
                        .unwrap()
                        .push(format!("rendered [{}]", rendered.join(", ")));
                }
            });

            while let Ok(snapshot) = renderer_rx.recv() {
                mirror.sync_from(&snapshot);
            }

            render_effect.dispose();
        }
    });

    let collision = thread::spawn({
        let overlap_log = overlap_log.clone();
        move || {
            let snapshot = collision_rx
                .recv()
                .expect("the writer broadcasts an initial scene");
            let mut mirror = scene::Reactive::new(snapshot);

            let overlap_effect = effect({
                let mirror = mirror.clone();
                move || {
                    let parts = mirror.get_parts();
                    if parts.len() < 2 {
                        overlap_log
                            .lock()
                            .unwrap()
                            .push("fewer than two objects to compare".to_string());
                    }
                    for (index, first) in parts.iter().enumerate() {
                        for second in &parts[index + 1..] {
                            let distance = distance_between(first, second);
                            if distance < CLEARANCE {
                                overlap_log.lock().unwrap().push(format!(
                                    "{} and {} overlap at distance {:.2}",
                                    first.name, second.name, distance
                                ));
                            } else {
                                overlap_log.lock().unwrap().push(format!(
                                    "{} and {} do not overlap ({:.2} apart)",
                                    first.name, second.name, distance
                                ));
                            }
                        }
                    }
                }
            });

            while let Ok(snapshot) = collision_rx.recv() {
                mirror.sync_from(&snapshot);
            }

            overlap_effect.dispose();
        }
    });

    writer.join().expect("the writer thread panicked");
    renderer.join().expect("the renderer thread panicked");
    collision.join().expect("the collision thread panicked");

    assert_eq!(
        *ui_log.lock().unwrap(),
        [
            "Workshop lists []",
            "Workshop lists [cube]",
            "Workshop lists [cube, sphere]",
            "Workshop lists [cube, sphere]",
            "Workshop lists [sphere]",
        ]
    );

    assert_eq!(
        *render_log.lock().unwrap(),
        [
            "rendered []",
            "rendered [cube]",
            "rendered [cube, sphere]",
            "rendered [cube, sphere]",
            "rendered [sphere]",
        ]
    );

    assert_eq!(
        *overlap_log.lock().unwrap(),
        [
            "fewer than two objects to compare",
            "fewer than two objects to compare",
            "cube and sphere do not overlap (10.00 apart)",
            "cube and sphere overlap at distance 1.00",
            "fewer than two objects to compare",
        ]
    );
}
