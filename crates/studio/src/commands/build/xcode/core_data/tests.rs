use super::*;
const SOURCE: &str = r#"<model><entity name="Item" representedClassName=".Item"><attribute name="title" attributeType="String" optional="YES"/></entity></model>"#;
#[test]
fn core_data_archives_and_versions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let src = root.path().join("Store.xcdatamodeld");
    let first = src.join("First.xcdatamodel");
    fs::create_dir_all(&first)?;
    fs::write(first.join("contents"), SOURCE)?;
    let single = root.path().join("First.mom");
    compile(&first, &single, "Demo")?;
    let archive = Value::from_file(&single)?;
    let archive = archive.as_dictionary().unwrap();
    assert_eq!(archive["$archiver"].as_string(), Some("NSKeyedArchiver"));
    let objects = archive["$objects"].as_array().unwrap();
    assert!(objects.iter().any(|o| o.as_string() == Some("Demo.Item")));
    assert!(objects.iter().any(|o| {
        o.as_dictionary()
            .and_then(|d| d.get("$classname"))
            .and_then(Value::as_string)
            == Some("NSManagedObjectModel")
    }));
    let second = src.join("Second.xcdatamodel");
    fs::create_dir(&second)?;
    fs::write(second.join("contents"), SOURCE.replace("title", "name"))?;
    let mut selection = Dictionary::new();
    selection.insert("_XCCurrentVersionName".into(), "Second.xcdatamodel".into());
    Value::Dictionary(selection).to_file_xml(src.join(".xccurrentversion"))?;
    let output = root.path().join("Store.momd");
    compile(&src, &output, "Demo")?;
    let info = Value::from_file(output.join("VersionInfo.plist"))?;
    let info = info.as_dictionary().unwrap();
    assert_eq!(
        info["NSManagedObjectModel_CurrentVersionName"].as_string(),
        Some("Second")
    );
    let hashes = info["NSManagedObjectModel_VersionHashes"]
        .as_dictionary()
        .unwrap();
    assert_eq!(
        hashes["First"].as_dictionary().unwrap()["Item"]
            .as_data()
            .unwrap()
            .len(),
        32
    );
    assert_ne!(hashes["First"], hashes["Second"]);
    assert_eq!(fs::read(single)?, fs::read(output.join("First.mom"))?);
    assert!(compile(&src, &output, "Demo").is_err());
    assert!(output.join("Second.mom").is_file());
    Ok(())
}

#[test]
fn core_data_invalid_version_does_not_publish() -> Result<()> {
    let root = tempfile::tempdir()?;
    let src = root.path().join("Store.xcdatamodeld");
    let output = root.path().join("Store.momd");
    for (name, xml) in [
        ("A", SOURCE),
        (
            "B",
            "<model><entity name=\"X\" parentEntity=\"Missing\"/></model>",
        ),
    ] {
        let path = src.join(format!("{name}.xcdatamodel"));
        fs::create_dir_all(&path)?;
        fs::write(path.join("contents"), xml)?;
    }
    assert!(compile(&src, &output, "Demo").is_err());
    assert!(!output.exists());
    Ok(())
}

#[test]
fn core_data_abstract_entity_matches_xcode_hash() {
    // Xcode 27.2 VersionInfo.plist from Paron's Entities model.
    let m=model::Model::read(r#"<model><entity name="InheritBase" representedClassName="InheritBase" syncable="YES" isAbstract="YES"><attribute name="x" optional="YES" attributeType="String"/></entity></model>"#,"App").unwrap();
    let (hashes, _) = hash::version(&m);
    assert_eq!(
        hashes[0].map(|b| format!("{b:02x}")).concat(),
        "bbda97376a1aa4b2271024d39dc06807468752ccfd9dda5d88b187a86a7fd8dd"
    );
}

#[test]
fn core_data_fetches_and_expressions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let src = root.path().join("Data.xcdatamodel");
    fs::create_dir(&src)?;
    fs::write(
        src.join("contents"),
        r#"<model>
<entity name="Item" representedClassName=".Outer.Item">
<attribute name="title" attributeType="String"/>
<attribute name="timestamp" attributeType="Date" derived="YES" derivationExpression="now()"/>
<fetchedProperty name="matches"><fetchRequest entity="Item" predicateString="title == $FETCH_SOURCE.title"/></fetchedProperty>
</entity>
<fetchRequest name="Find" entity="Item" fetchLimit="7" fetchBatchSize="4" predicateString="title BEGINSWITH[cd] $prefix AND title != nil"/>
</model>"#,
    )?;
    let out = src.with_extension("mom");
    compile(&src, &out, "App")?;
    let archive = Value::from_file(out)?;
    let objects = archive.as_dictionary().unwrap()["$objects"]
        .as_array()
        .unwrap();
    assert!(objects.iter().any(|o| o.as_string() == Some("App.Item")));
    let records = || objects.iter().filter_map(Value::as_dictionary);
    for class in [
        "NSDerivedAttributeDescription",
        "NSFetchedPropertyDescription",
        "NSCompoundPredicate",
        "NSVariableExpression",
    ] {
        assert!(
            records().any(|o| o.get("$classname").and_then(Value::as_string) == Some(class)),
            "{class}"
        );
    }
    assert!(records().any(
        |o| o.get("NSFetchLimit").and_then(Value::as_signed_integer) == Some(7)
            && o["NSBatchSize"].as_signed_integer() == Some(4)
    ));
    assert!(records().any(|o| o.get("NSFlags").and_then(Value::as_signed_integer) == Some(3)));
    Ok(())
}

#[test]
fn core_data_invalid_fetches_do_not_publish() -> Result<()> {
    let root = tempfile::tempdir()?;
    let src = root.path().join("Data.xcdatamodel");
    fs::create_dir(&src)?;
    let out = src.with_extension("mom");
    for request in [
        r#"<fetchRequest name="F" entity="Unknown"/>"#,
        r#"<fetchRequest name="F" entity="Item" predicateString="title =="/>"#,
        r#"<fetchRequest name="F" entity="Item"/><fetchRequest name="F" entity="Item"/>"#,
    ] {
        fs::write(
            src.join("contents"),
            SOURCE.replace("</model>", &format!("{request}</model>")),
        )?;
        assert!(compile(&src, &out, "App").is_err(), "{request}");
        assert!(!out.exists());
    }
    Ok(())
}
