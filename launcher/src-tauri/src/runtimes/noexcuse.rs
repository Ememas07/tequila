//! Optional Native FSR 3x–6x provider. Download directly from the publishers.
//! Only the pinned shader builder runs, never the game's installer or uninstaller.
use super::*;
use std::os::windows::{fs::MetadataExt, process::CommandExt};
use std::process::Command;

const AMD: &str = "amd_fidelityfx_framegeneration_dx12.dll";
const PROVIDER: &str = "nvngx_dlssg.dll";
const CORE: &str = "fsr402_core.dll";
const CONFIG: &str = "rdna3_mlfg.ini";
const DXC_URL: &str = "https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.8.2502/dxc_2025_02_20.zip";
const DXC_SHA: &str = "70b1913a1bfce4a3e1a5311d16246f4ecdf3a3e613abec8aa529e57668426f85";
const TOOLS: &[&str] = &[
    "setup_shaders.ps1",
    "tools_bin/extract_4k_shaders.exe",
    "tools_bin/gen_rdna2_conv.exe",
    "tools_bin/gen_rdna2_fasternet.exe",
    "tools_bin/gen_rdna3_fasternet.exe",
    "tools_bin/pack_island.exe",
    "tools_bin/pack_rdna2.exe",
    "tools_bin/patch_rdna2_fast_swm.exe",
    "tools_bin/transpile_fp8_island.exe",
    "tools_bin/transpile_rdna2_swm.exe",
];

pub(super) const PACKAGE: Package = Package {
    id: "noexcuse",
    title: "AMD FSR 3x-6x Framegen",
    detail: "Experimental FSR Framegen with 3x-6x modes. Supports RDNA2 - RDNA4 GPUs",
    folder: "native/mfg3",
    source: Source::Archive {
        url: "https://github.com/versodv/NoExcuse-FG/releases/download/v1.7.3/noexcuse-fg-v1.7.3-release.zip",
        pin: Some("e5c8f74ead67c5d63e2bbab4260a6becc0b557945eef4a4d6924d50ed0d0ee42"),
    },
    members: &[
        Member::new(
            "LICENSE",
            "LICENSE",
            "3c4ae333f8287aa08b35794dc74ce0d20af18dcf771902e9a2aa8333aa700e4c",
        ),
        Member::new(
            CORE,
            "",
            "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6",
        ),
        Member::new(
            CONFIG,
            CONFIG,
            "2c7025bc7bc80fc5a4ea7f5b3b7383ab7c3d9a063448329ee5c0ed5f9e7617b4",
        ),
        Member::new(
            "rdna2_shaders.bin",
            "",
            "1e03eac77533bc02dd77c7d0d096c255766006b2cbfa23586cac35610d9d732e",
        ),
        Member::new(
            "rdna2_int8_shaders.bin",
            "",
            "3908ab601a2745c1b1f7f0f2c27fb2c981df351c7b5d833bd4d0082a7351a7e8",
        ),
        Member::new(
            "rdna2_int8_static_shaders.bin",
            "",
            "0aefde6b97935c9aa33206108ecd3d5130136cd2baba19eab75c98166a9e0d92",
        ),
        Member::new(
            "rdna3_island.bin",
            "",
            "78fd84ab9880465d563d7dcdda7ca8f382b29bad26614d29c68fe36f8d4fd16c",
        ),
        // Install last so a first installation cannot become loadable halfway through.
        Member::new(
            PROVIDER,
            AMD,
            "06bbb1a6c38af90022e94aa9cb068dc778d1f7b00174f66a16ba3ac880e6d858",
        ),
    ],
};

fn directory(path: &Path) -> Result<()> {
    if !path.try_exists()? {
        fs::create_dir(path)?;
    }
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & 0x400 == 0,
        "Expected an ordinary runtime directory at {}",
        path.display()
    );
    Ok(())
}

fn unpack(file: NamedTempFile, pin: &str, names: &[&str], dest: &Path) -> Result<()> {
    let mut file = file;
    verify(&hash(&mut file, MAX_DOWNLOAD)?, pin, "runtime archive")?;
    file.rewind()?;
    let mut zip = ZipArchive::new(file)?;
    for &name in names {
        let path = dest.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut out = File::create_new(&path)?;
        let mut entry = zip
            .by_name(name)
            .with_context(|| format!("Missing {name}"))?;
        ensure!(
            entry.size() <= MAX_MEMBER,
            "Oversized archive member {name}"
        );
        let bytes = std::io::copy(&mut entry.by_ref().take(MAX_MEMBER + 1), &mut out)?;
        ensure!(bytes == entry.size(), "Incomplete archive member {name}");
    }
    Ok(())
}

fn build_packs(work: &Path) -> Result<()> {
    let shell = PathBuf::from(std::env::var_os("SystemRoot").context("Missing Windows directory")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
    let modules = shell.parent().unwrap().join("Modules");
    let output = Command::new(shell)
        .env("PSModulePath", modules)
        .current_dir(work)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "RemoteSigned",
            "-File",
        ])
        .arg(work.join("setup_shaders.ps1"))
        .arg("-OrigDll")
        .arg(work.join(CORE))
        .arg("-DxcPath")
        .arg(work.join("bin/x64/dxc.exe"))
        .arg("-OutDir")
        .arg(work)
        .args(["-NoCacheCopy", "-NoGui", "-ForceBuildPacks", "-Jobs"])
        .arg(jobs.to_string())
        .env("TEMP", work)
        .env("TMP", work)
        .env("LOCALAPPDATA", work)
        .env("USERPROFILE", work)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .context("Starting NoExcuse-FG shader setup")?;
    ensure!(
        output.status.success(),
        "Shader setup failed: {}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(500)
            .collect::<String>()
    );
    Ok(())
}

pub(super) fn install(app: Option<&AppHandle>, client: &Client, root: &Path) -> Result<()> {
    let report = |text| {
        if let Some(app) = app {
            progress(app, &PACKAGE, text, 0, None)
        }
    };
    let native = root.join("native");
    directory(&native)?;
    let dir = root.join(PACKAGE.folder);
    directory(&dir)?;
    let scratch = tempfile::Builder::new().prefix("fg-").tempdir_in(&native)?;
    let work = scratch.path();
    let Source::Archive {
        url,
        pin: Some(pin),
    } = PACKAGE.source
    else {
        unreachable!()
    };
    let release = download(app, client, &PACKAGE, work, url, "Downloading NoExcuse-FG")?;
    let mut names = TOOLS.to_vec();
    names.extend_from_slice(&["LICENSE", CONFIG, AMD]);
    unpack(release, pin, &names, work)?;
    fs::rename(work.join(AMD), work.join(PROVIDER))?;
    let dxc = download(
        app,
        client,
        &PACKAGE,
        work,
        DXC_URL,
        "Downloading Microsoft DXC",
    )?;
    unpack(
        dxc,
        DXC_SHA,
        &[
            "bin/x64/dxc.exe",
            "bin/x64/dxcompiler.dll",
            "bin/x64/dxil.dll",
        ],
        work,
    )?;

    // Reuse standard FSR if available. Fill missing dependencies in the same click,
    // preserving custom upscalers and keeping the private core separate.
    let fsr = lookup("fsr")?;
    let Source::Files { base } = fsr.source else {
        unreachable!()
    };
    let fsr_dir = root.join(fsr.folder);
    directory(&fsr_dir)?;
    let mut missing = Vec::new();
    for member in fsr.members {
        let local = fsr_dir.join(member.name);
        let exists = local.is_file();
        if exists && member.name != AMD {
            continue;
        }
        if exists && hash(File::open(&local)?, MAX_MEMBER)? == member.sha256 {
            fs::copy(&local, work.join(CORE))?;
            continue;
        }
        let source = download(
            app,
            client,
            &PACKAGE,
            work,
            &format!("{base}/{}", member.name),
            member.name,
        )?;
        let checked = stage(source, work, member)?;
        if member.name == AMD {
            fs::copy(checked.path(), work.join(CORE))?;
        }
        if !exists {
            missing.push((member, checked));
        }
    }
    let core = PACKAGE.members.iter().find(|m| m.name == CORE).unwrap();
    verify(
        &hash(File::open(work.join(CORE))?, MAX_MEMBER)?,
        core.sha256,
        CORE,
    )?;
    let config = fs::read_to_string(work.join(CONFIG))?;
    let configured = config
        .split_inclusive('\n')
        .map(|line| {
            if line.starts_with(';') {
                return line.to_owned();
            }
            line.replace("FrameGenMode=AUTO", "FrameGenMode=3")
                .replace("FrameGenMultiplier=2", "FrameGenMultiplier=3")
                .replace("DfgAdaptive=1", "DfgAdaptive=0")
                .replace("Telemetry=1", "Telemetry=0")
                .replace("DepthAwareMfg=0", "DepthAwareMfg=1")
                .replace("QueueCut=Auto", "QueueCut=Off")
        })
        .collect::<String>();
    fs::write(work.join(CONFIG), configured)?;
    report("Building local Radeon shaders. This can take a few minutes…");
    build_packs(work)?;
    report("Verifying NoExcuse-FG and shader packs");
    let staged = PACKAGE
        .members
        .iter()
        .map(|member| {
            let input = File::open(work.join(member.name))
                .with_context(|| format!("Missing {}", member.name))?;
            Ok((member, stage(input, work, member)?))
        })
        .collect::<Result<Staged<'_>>>()?;
    commit(&fsr_dir, missing)?;
    commit(&dir, staged)?;
    ensure!(
        status(root, &PACKAGE).status == State::Verified,
        "NoExcuse-FG installation incomplete"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_and_private() {
        let package = lookup("noexcuse").unwrap();
        assert_eq!(package.folder, "native/mfg3");
        assert!(!bulk_packages().any(|p| p.id == package.id));
        let root = tempfile::tempdir().unwrap();
        assert!(status(root.path(), package).status == State::Missing);
        let mut bad = NamedTempFile::new_in(root.path()).unwrap();
        bad.write_all(b"wrong release").unwrap();
        bad.rewind().unwrap();
        assert!(unpack(bad, DXC_SHA, &["dxc.exe"], root.path()).is_err());
        assert!(!root.path().join("dxc.exe").exists());
    }

    #[test]
    #[ignore = "downloads verified tools and exercises an existing FSR installation"]
    fn install_beside_fsr() -> Result<()> {
        let root = tempfile::Builder::new().prefix("Existing FSR ").tempdir()?;
        let fsr = root.path().join("fsr");
        fs::create_dir(&fsr)?;
        let custom = fsr.join("amd_fidelityfx_upscaler_dx12.dll");
        fs::write(&custom, b"custom version")?;
        let client = Client::builder()
            .https_only(true)
            .user_agent("LARP Launcher/0.1")
            .timeout(Duration::from_secs(900))
            .build()?;
        install(None, &client, root.path())?;
        assert_eq!(fs::read(custom)?, b"custom version");
        ensure!(status(root.path(), &PACKAGE).status == State::Verified);
        Ok(())
    }

    #[test]
    #[ignore = "downloads pinned release tools and builds shader packs"]
    fn clean_noexcuse_install() -> Result<()> {
        let root = tempfile::Builder::new().prefix("Test Folder ").tempdir()?;
        let client = Client::builder()
            .https_only(true)
            .user_agent("LARP Launcher/0.1")
            .timeout(Duration::from_secs(900))
            .build()?;
        install(None, &client, root.path())?;
        assert!(status(root.path(), &PACKAGE).status == State::Verified);
        assert!(status(root.path(), lookup("fsr")?).status == State::Verified);
        assert!(!root.path().join("dlss").exists());
        assert_eq!(fs::read_dir(root.path().join("native"))?.count(), 1);
        let loader = root.path().join("fsr/amd_fidelityfx_loader_dx12.dll");
        let bytes = fs::read(&loader)?;
        fs::remove_file(&loader)?;
        assert!(status(root.path(), &PACKAGE).status == State::Missing);
        fs::write(&loader, bytes)?;
        let dll = root.path().join(PACKAGE.folder).join(PROVIDER);
        fs::write(&dll, b"wrong DLL")?;
        assert!(status(root.path(), &PACKAGE).status == State::Installed);
        fs::remove_file(dll)?;
        assert!(status(root.path(), &PACKAGE).status == State::Missing);
        Ok(())
    }
}
