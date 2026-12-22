//! Essais dans un vrai graphe DirectShow, comme le ferait une application : sans rien inscrire
//! dans le registre.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ptw_image_partagee::{ImageI420, MemoirePartagee, maintenant_ms};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::KernelStreaming::IKsPropertySet;
use windows::Win32::Media::MediaFoundation::{AMPROPSETID_Pin, PIN_CATEGORY_CAPTURE};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{GUID, HRESULT, IUnknown, Interface, interface, w};

use crate::filtre::Filtre;
use crate::format::{Format, Pixels, TypeMedia, liberer};

const CLSID_SAMPLE_GRABBER: GUID = GUID::from_u128(0xc1f400a0_3f08_11d3_9f0b_006008039e37);
const CLSID_NULL_RENDERER: GUID = GUID::from_u128(0xc1f400a4_3f08_11d3_9f0b_006008039e37);

/// Filtre de Windows (qedit.dll) qui garde une copie de la dernière image reçue.
#[interface("6b652fff-11fe-4fce-92ad-0266b5d7c78f")]
unsafe trait ISampleGrabber: IUnknown {
    fn SetOneShot(&self, un_seul: i32) -> HRESULT;
    fn SetMediaType(&self, t: *const std::ffi::c_void) -> HRESULT;
    fn GetConnectedMediaType(&self, t: *mut std::ffi::c_void) -> HRESULT;
    fn SetBufferSamples(&self, garder: i32) -> HRESULT;
    fn GetCurrentBuffer(&self, taille: *mut i32, tampon: *mut i32) -> HRESULT;
}

unsafe fn broche(filtre: &IBaseFilter, sens: PIN_DIRECTION) -> IPin {
    unsafe {
        let pins = filtre.EnumPins().unwrap();
        loop {
            let mut pin = [None];
            assert!(pins.Next(&mut pin, None).is_ok(), "aucune broche dans ce sens");
            let pin = pin[0].take().expect("aucune broche dans ce sens");
            if pin.QueryDirection().unwrap() == sens {
                return pin;
            }
        }
    }
}

/// Les essais partagent la mémoire nommée : un seul à la fois.
static UN_SEUL: Mutex<()> = Mutex::new(());

struct Graphe {
    _seul: MutexGuard<'static, ()>,
    graphe: IGraphBuilder,
    camera: IBaseFilter,
    sortie: IPin,
    capture: ISampleGrabber,
    entree: IPin,
}

impl Graphe {
    unsafe fn nouveau() -> Self {
        unsafe {
            let seul = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let graphe: IGraphBuilder = CoCreateInstance(&FilgraphManager, None, CLSCTX_INPROC_SERVER).unwrap();
            let camera = Filtre::creer().unwrap();
            let capture: IBaseFilter = CoCreateInstance(&CLSID_SAMPLE_GRABBER, None, CLSCTX_INPROC_SERVER).unwrap();
            let fin: IBaseFilter = CoCreateInstance(&CLSID_NULL_RENDERER, None, CLSCTX_INPROC_SERVER).unwrap();
            graphe.AddFilter(&camera, w!("camera")).unwrap();
            graphe.AddFilter(&capture, w!("capture")).unwrap();
            graphe.AddFilter(&fin, w!("fin")).unwrap();
            let (sortie, entree) = (broche(&camera, PINDIR_OUTPUT), broche(&capture, PINDIR_INPUT));
            graphe.ConnectDirect(&sortie, &entree, None).unwrap();
            graphe.ConnectDirect(&broche(&capture, PINDIR_OUTPUT), &broche(&fin, PINDIR_INPUT), None).unwrap();
            let capture: ISampleGrabber = capture.cast().unwrap();
            capture.SetBufferSamples(1).unwrap();
            Self { _seul: seul, graphe, camera, sortie, capture, entree }
        }
    }

    unsafe fn derniere_image(&self) -> Option<Vec<u8>> {
        unsafe {
            let mut taille = 0;
            self.capture.GetCurrentBuffer(&mut taille, std::ptr::null_mut()).ok().ok()?;
            let mut tampon = vec![0i32; taille as usize / 4 + 1];
            self.capture.GetCurrentBuffer(&mut taille, tampon.as_mut_ptr()).ok().ok()?;
            Some(tampon.iter().flat_map(|v| v.to_le_bytes()).take(taille as usize).collect())
        }
    }
}

/// Envoie une image unie, comme le récepteur.
fn envoyer(memoire: &MemoirePartagee, y: u8, u: u8, v: u8) {
    let (l, h) = (320, 180);
    let (py, pu, pv) = (vec![y; l * h], vec![u; l * h / 4], vec![v; l * h / 4]);
    let i420 = ImageI420 { largeur: l, hauteur: h, y: &py, u: &pu, v: &pv, pas_y: l, pas_u: l / 2, pas_v: l / 2 };
    assert!(memoire.zone().ecrire_i420(&i420, maintenant_ms()));
}

#[test]
fn une_application_recoit_les_images_dans_tous_les_formats() {
    unsafe {
        let g = Graphe::nouveau();
        let reglage: IAMStreamConfig = g.sortie.cast().unwrap();
        let controle: IMediaControl = g.graphe.cast().unwrap();
        for format in Format::tous() {
            // Change le format alors que l'application est déjà connectée.
            reglage.SetFormat(TypeMedia::nouveau(&format).unwrap().pointeur()).unwrap();
            let actuel = reglage.GetFormat().unwrap();
            assert_eq!(Format::lire(actuel), Some(format));
            liberer(actuel);

            controle.Run().unwrap();
            assert!(reglage.SetFormat(std::ptr::null()).is_err(), "format changé en pleine lecture");
            let mut centre = None;
            let mut nombre = 0;
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(20));
                if let Ok(m) = MemoirePartagee::ouvrir() {
                    envoyer(&m, 200, 90, 160);
                    nombre += 1;
                }
                if nombre > 5 && let Some(image) = g.derniere_image() {
                    assert_eq!(image.len(), format.taille());
                    let (l, h) = (format.largeur, format.hauteur);
                    let (x, y) = (l / 2, h / 2);
                    centre = Some(match format.pixels {
                        Pixels::Nv12 => {
                            let uv = l * h + y / 2 * l + x;
                            [image[y * l + x], image[uv], image[uv + 1]]
                        }
                        Pixels::Yuy2 => {
                            let p = (y * l + x) * 2;
                            [image[p], image[p + 1], image[p + 3]]
                        }
                        Pixels::I420 => {
                            let u = l * h + y / 2 * (l / 2) + x / 2;
                            [image[y * l + x], image[u], image[u + l * h / 4]]
                        }
                    });
                    if centre == Some([200, 90, 160]) {
                        break;
                    }
                }
            }
            controle.Stop().unwrap();
            assert_eq!(centre, Some([200, 90, 160]), "{format:?}");
        }
        // Rien ne reste ouvert une fois la webcam arrêtée.
        assert!(MemoirePartagee::ouvrir().is_err());
    }
}

#[test]
fn cadence_arrets_et_liberation() {
    unsafe {
        let g = Graphe::nouveau();
        let controle: IMediaControl = g.graphe.cast().unwrap();
        for _ in 0..20 {
            controle.Pause().unwrap();
            controle.Run().unwrap();
            controle.Stop().unwrap();
        }
        // Pause sans lecture : l'application reçoit une image et le graphe se dit prêt.
        controle.Pause().unwrap();
        assert_eq!(controle.GetState(2000).unwrap(), State_Paused.0);
        controle.Stop().unwrap();

        let mut infos = FILTER_INFO::default();
        g.camera.QueryFilterInfo(&mut infos).unwrap();
        assert!(infos.pGraph.is_some());
        std::mem::ManuallyDrop::drop(&mut infos.pGraph);

        // La sortie connaît son filtre, sans le retenir en vie.
        let mut infos = PIN_INFO::default();
        g.sortie.QueryPinInfo(&mut infos).unwrap();
        assert!(infos.pFilter.as_ref() == Some(&g.camera));
        std::mem::ManuallyDrop::drop(&mut infos.pFilter);
        assert!(g.entree.ConnectedTo().unwrap() == g.sortie);

        let Graphe { _seul, graphe, camera, sortie, capture, entree } = g;
        let faible = camera.downgrade().unwrap();
        drop((graphe, controle, camera, capture, entree));
        assert!(faible.upgrade().is_none(), "le filtre n'est pas libéré");
        assert!(sortie.ConnectedTo().is_err());
        let mut infos = PIN_INFO::default();
        sortie.QueryPinInfo(&mut infos).unwrap();
        assert!(infos.pFilter.is_none());
    }
}

#[test]
fn se_presente_comme_une_capture() {
    unsafe {
        let g = Graphe::nouveau();
        let proprietes: IKsPropertySet = g.sortie.cast().unwrap();
        let mut categorie = GUID::zeroed();
        let mut rendus = 0;
        let pointeur = &mut categorie as *mut GUID as *mut _;
        proprietes.Get(&AMPROPSETID_Pin, 0, std::ptr::null(), 0, pointeur, 16, &mut rendus).unwrap();
        assert_eq!((categorie, rendus), (PIN_CATEGORY_CAPTURE, 16));

        let reglage: IAMStreamConfig = g.sortie.cast().unwrap();
        let (mut nombre, mut taille) = (0, 0);
        reglage.GetNumberOfCapabilities(&mut nombre, &mut taille).unwrap();
        assert_eq!((nombre, taille), (9, 128));
        for i in 0..nombre {
            let mut t = std::ptr::null_mut();
            let mut capacites = VIDEO_STREAM_CONFIG_CAPS::default();
            reglage.GetStreamCaps(i, &mut t, &mut capacites as *mut _ as *mut u8).unwrap();
            assert_eq!(Format::lire(t), Some(Format::tous()[i as usize]));
            liberer(t);
        }
    }
}

/// `cargo test --release -p ptw_camera_dshow -- --ignored --nocapture`
#[test]
#[ignore = "mesure de durée"]
fn duree_par_format() {
    let _seul = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let memoire = MemoirePartagee::creer_session().unwrap();
    let mut generateur = ptw_image_partagee::Generateur::nouveau(MemoirePartagee::creer_session, |_| {});
    let mut nv12 = Vec::new();
    for format in Format::tous() {
        let mut dest = vec![0; format.taille()];
        for (l, h) in [(1280, 720), (1920, 1080)] {
            let plan = vec![128; l * h];
            let i420 =
                ImageI420 { largeur: l, hauteur: h, y: &plan, u: &plan, v: &plan, pas_y: l, pas_u: l / 2, pas_v: l / 2 };
            assert!(memoire.zone().ecrire_i420(&i420, maintenant_ms()));
            let debut = std::time::Instant::now();
            for _ in 0..100 {
                crate::diffusion::remplir(&mut generateur, &mut nv12, &format, &mut dest);
            }
            println!("{l}x{h} vers {format:?} : {:.2} ms", debut.elapsed().as_secs_f64() * 10.0);
        }
    }
}
