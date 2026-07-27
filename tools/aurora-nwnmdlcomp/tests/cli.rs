use std::{error::Error, fs};

use assert_cmd::cargo::cargo_bin_cmd;
use nwnrs_types::mdl::parse_binary_model_bytes;
use predicates::str::contains;
use tempfile::tempdir;

const MODEL: &str = "\
newmodel demo
setsupermodel demo null
beginmodelgeom demo
node dummy demo
  parent null
endnode
endmodelgeom demo
donemodel
";

const EXTERNAL_MATERIAL_MODEL: &str = "\
newmodel material_demo
setsupermodel material_demo null
beginmodelgeom material_demo
node trimesh body
  parent null
  materialname material_demo
  verts 3
    0 0 0
    1 0 0
    0 1 0
  tverts 3
    0 0 0
    1 0 0
    0 1 0
  faces 1
    0 1 2 1 0 1 2 0
endnode
endmodelgeom material_demo
donemodel material_demo
";

#[test]
fn cli_compiles_decompiles_and_validates() -> Result<(), Box<dyn Error>> {
    let directory = tempdir()?;
    let source = directory.path().join("demo.mdl.ascii");
    let binary = directory.path().join("demo.mdl");
    let ascii = directory.path().join("rebuilt.mdl.ascii");
    fs::write(&source, MODEL)?;

    cargo_bin_cmd!("nwnmdlcomp")
        .args(["compile", "--output"])
        .arg(&binary)
        .arg(&source)
        .assert()
        .success()
        .stdout(contains("demo.mdl.ascii"));

    cargo_bin_cmd!("nwnmdlcomp")
        .args(["decompile", "--output"])
        .arg(&ascii)
        .arg(&binary)
        .assert()
        .success();

    cargo_bin_cmd!("nwnmdlcomp")
        .arg("validate")
        .arg(&ascii)
        .assert()
        .success()
        .stdout(contains("OK"));

    let rebuilt = fs::read_to_string(ascii)?;
    assert!(rebuilt.contains("node dummy demo"));
    Ok(())
}

#[test]
fn cli_uses_external_mtr_render_hint_for_tangent_space() -> Result<(), Box<dyn Error>> {
    let directory = tempdir()?;
    let source = directory.path().join("material_demo.mdl.ascii");
    let material = directory.path().join("material_demo.mtr");
    let binary = directory.path().join("material_demo.mdl");
    fs::write(&source, EXTERNAL_MATERIAL_MODEL)?;
    fs::write(&material, "renderhint NormalTangents\n")?;

    cargo_bin_cmd!("nwnmdlcomp")
        .args(["compile", "--output"])
        .arg(&binary)
        .arg(&source)
        .assert()
        .success();

    let compiled = parse_binary_model_bytes(&fs::read(binary)?)?;
    let mesh = compiled.nodes()[0]
        .mesh
        .as_ref()
        .ok_or("compiled fixture has no mesh")?;
    assert_eq!(mesh.render_hint, 2);
    assert_eq!(mesh.normals.len(), mesh.vertices.len());
    assert_eq!(mesh.tangents.len(), mesh.vertices.len());
    Ok(())
}
