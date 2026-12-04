use std::io::Cursor;

use serde_json::{Value, json};

use cityjson_json::{
    CityJsonSeqWriteOptions, FeatureStreamTransform, ReadOptions, append, read_feature,
    read_feature_stream, read_feature_with_base, read_model, write_feature_stream,
    write_feature_stream_with_base,
};
use cityjson_types::v2_0::{
    AffineTransform3D, AttributeValue, BBox, CityModelType, CityObject, CityObjectIdentifier,
    CityObjectType, GeometryDraft, GeometryType, LoD, OwnedCityModel, PointDraft,
    RealWorldCoordinate, Texture, Transform, UVCoordinate,
};
use cityjson_types::v2_0::{ImageType, TextureType};
use common::*;

mod common;

macro_rules! conformance_roundtrip_tests {
    ($assert_fn:ident; $($case_id:ident),+ $(,)?) => {
        $(
            #[test]
            fn $case_id() {
                let json_input = conformance_case_input(stringify!($case_id));
                $assert_fn(&json_input);
            }
        )+
    };
}

fn read_feature_with_base_str(
    feature_input: &str,
    base: &OwnedCityModel,
) -> cityjson_json::Result<OwnedCityModel> {
    read_feature_with_base(feature_input.as_bytes(), base, &ReadOptions::default())
}

fn stream_items(bytes: &[u8]) -> Vec<Value> {
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .collect::<serde_json::Result<Vec<_>>>()
        .unwrap()
}

fn assert_vertex_eq(actual: [f64; 3], expected: [f64; 3]) {
    for (actual_coord, expected_coord) in actual.into_iter().zip(expected) {
        assert!((actual_coord - expected_coord).abs() < f64::EPSILON);
    }
}

fn quantized_triangle(scale: [f64; 3], translate: [f64; 3], vertices: [[i32; 3]; 3]) -> Value {
    json!({
        "type": "CityJSON",
        "version": "2.0",
        "transform": {"scale": scale, "translate": translate},
        "CityObjects": {
            "surface": {
                "type": "GenericCityObject",
                "geometry": [{"type": "MultiSurface", "lod": "2", "boundaries": [[[0, 1, 2]]]}]
            }
        },
        "vertices": vertices
    })
}

#[test]
fn cityobject_building_address() {
    let json_input = conformance_case_input("cityobject_building_address");
    let expected: Value = serde_json::from_str(&json_input).unwrap();
    let model = read_model_str(&json_input);
    let cityobject = model.cityobjects().iter().next().unwrap().1;
    let addresses = match cityobject
        .extra()
        .unwrap()
        .get("address")
        .expect("address should exist")
    {
        AttributeValue::Vec(addresses) => addresses,
        other => panic!("expected address array, got {other:?}"),
    };

    assert_eq!(addresses.len(), 2);
    assert_eq!(model.geometry_count(), 2);
    for (address, expected_vertex) in addresses.iter().zip([0_u32, 1]) {
        let location = match address {
            AttributeValue::Map(address) => address
                .get("location")
                .expect("address location should exist"),
            other => panic!("expected address object, got {other:?}"),
        };
        let handle = match location {
            AttributeValue::Geometry(handle) => *handle,
            other => panic!("expected address location geometry, got {other:?}"),
        };
        let geometry = model
            .get_geometry(handle)
            .expect("address location should resolve");

        assert_eq!(geometry.type_geometry(), &GeometryType::MultiPoint);
        assert_eq!(geometry.lod(), Some(&LoD::LoD1));
        assert_eq!(
            geometry.boundaries().unwrap().vertices(),
            &[expected_vertex.into()]
        );
    }

    assert_eq!(write_value(&model), expected);
}

#[test]
fn read_feature_with_base_materializes_a_self_contained_feature_model() {
    let base = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform": {
                "scale": [0.5, 0.5, 1.0],
                "translate": [10.0, 20.0, 30.0]
            },
            "metadata": {
                "title": "base-root"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let feature_input = json!({
        "type": "CityJSONFeature",
        "id": "feature-1",
        "CityObjects": {
            "feature-1": {
                "type": "Building",
                "geometry": [{
                    "type": "MultiSurface",
                    "lod": "0",
                    "boundaries": [[[0, 2, 1]]]
                }]
            }
        },
        "vertices": [[0, 0, 0], [2, 0, 0], [1, 0, 0]]
    })
    .to_string();

    let model = read_feature_with_base_str(&feature_input, &base).unwrap();
    let vertices = model.vertices();
    let written = write_value(&model);

    assert_eq!(written["metadata"]["title"], "base-root");
    assert_eq!(
        written["transform"],
        json!({
            "scale": [0.5, 0.5, 1.0],
            "translate": [10.0, 20.0, 30.0]
        })
    );
    assert_eq!(
        written["vertices"],
        json!([[0, 0, 0], [2, 0, 0], [1, 0, 0]])
    );
    assert_eq!(
        written["CityObjects"]["feature-1"]["geometry"][0]["boundaries"],
        json!([[[0, 2, 1]]])
    );
    assert_vertex_eq(vertices.as_slice()[0].to_array(), [10.0, 20.0, 30.0]);
    assert_vertex_eq(vertices.as_slice()[2].to_array(), [10.5, 20.0, 30.0]);
}

#[test]
fn read_model_rejects_cityjsonfeature_roots() {
    let input = json!({
        "type": "CityJSONFeature",
        "id": "f1",
        "CityObjects": {
            "f1": { "type": "Building" }
        },
        "vertices": []
    })
    .to_string();

    let error = read_model(input.as_bytes(), &ReadOptions::default()).unwrap_err();
    assert!(error.to_string().contains("CityJSONFeature"));
}

#[test]
fn read_feature_rejects_cityjson_roots() {
    let input = json!({
        "type": "CityJSON",
        "version": "2.0",
        "transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},
        "CityObjects": {},
        "vertices": []
    })
    .to_string();

    let error = read_feature(input.as_bytes(), &ReadOptions::default()).unwrap_err();
    assert!(error.to_string().contains("CityJSON"));
}

#[test]
fn serialize_quantizes_root_vertices_only() {
    let mut model = OwnedCityModel::new(CityModelType::CityJSON);
    model.transform_mut();
    model
        .metadata_mut()
        .set_geographical_extent(BBox::new(1.1, 2.2, 3.3, 4.4, 5.5, 6.6));
    model
        .add_vertex(RealWorldCoordinate::new(1.25, 2.5, 3.75))
        .unwrap();
    model
        .add_template_vertex(RealWorldCoordinate::new(4.125, 5.25, 6.875))
        .unwrap();
    model
        .add_uv_coordinate(UVCoordinate::new(0.125, 0.875))
        .unwrap();
    let mut texture = Texture::new("texture.png".to_string(), ImageType::Png);
    texture.set_texture_type(Some(TextureType::Specific));
    model.add_texture(texture).unwrap();

    let written = write_value(&model);

    let root_vertices = written["vertices"].as_array().unwrap();
    assert_eq!(root_vertices.len(), 1);
    assert!(
        root_vertices[0]
            .as_array()
            .unwrap()
            .iter()
            .all(|coordinate| coordinate.is_i64() || coordinate.is_u64())
    );

    let template_vertices = written["geometry-templates"]["vertices-templates"]
        .as_array()
        .unwrap();
    assert_eq!(template_vertices.len(), 1);
    assert!(
        template_vertices[0]
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_f64)
    );

    let texture_vertices = written["appearance"]["vertices-texture"]
        .as_array()
        .unwrap();
    assert_eq!(texture_vertices.len(), 1);
    assert!(
        texture_vertices[0]
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_f64)
    );

    let extent = written["metadata"]["geographicalExtent"]
        .as_array()
        .unwrap();
    assert_eq!(extent.len(), 6);
    assert!(extent.iter().all(Value::is_f64));
}

#[test]
fn serialize_omits_empty_appearance_and_geometry_templates_sections() {
    let model = OwnedCityModel::new(CityModelType::CityJSON);
    let written = write_value(&model);

    assert!(written.get("appearance").is_none());
    assert!(written.get("geometry-templates").is_none());
}

#[test]
fn serialize_geometry_instance_keeps_float_sections() {
    let mut model = OwnedCityModel::new(CityModelType::CityJSON);

    let template = GeometryDraft::multi_point(
        Some(LoD::LoD1),
        [PointDraft::new(RealWorldCoordinate::new(0.25, 0.5, 0.75))],
    )
    .insert_template_into(&mut model)
    .unwrap();

    let geometry = GeometryDraft::instance(
        template,
        RealWorldCoordinate::new(1.25, 2.5, 3.75),
        AffineTransform3D::default(),
    )
    .insert_into(&mut model)
    .unwrap();

    let mut cityobject = CityObject::new(
        CityObjectIdentifier::new("instance-1".to_string()),
        CityObjectType::Building,
    );
    cityobject.add_geometry(geometry);
    model.cityobjects_mut().add(cityobject).unwrap();

    let written = write_value(&model);
    let root_vertices = written["vertices"].as_array().unwrap();
    assert_eq!(root_vertices.len(), 1);
    // -- uncompressed document: vertices keep their real-world fractional
    //    values instead of being rounded to integers
    assert!(
        root_vertices[0]
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_f64)
    );
    assert_eq!(
        root_vertices[0][0].as_f64().unwrap().to_bits(),
        1.25_f64.to_bits()
    );
    assert_eq!(
        root_vertices[0][1].as_f64().unwrap().to_bits(),
        2.5_f64.to_bits()
    );
    assert_eq!(
        root_vertices[0][2].as_f64().unwrap().to_bits(),
        3.75_f64.to_bits()
    );

    let geometry = &written["CityObjects"]["instance-1"]["geometry"][0];
    let boundaries = geometry["boundaries"].as_array().unwrap();
    assert!(boundaries[0].as_f64().is_some());
    assert!(
        geometry["transformationMatrix"]
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_f64)
    );
}

#[test]
fn repeated_roundtrips_preserve_unquantized_vertex_bits() {
    let coordinates = [51.248_178_375_505_404, -93.311_370_376_880_33, -0.0];
    let mut model = OwnedCityModel::new(CityModelType::CityJSON);
    model
        .add_vertex(RealWorldCoordinate::from(coordinates))
        .unwrap();
    let expected = coordinates.map(f64::to_bits);

    for cycle in 1..=100 {
        model = read_model_bytes(&write_bytes(&model));
        let actual = model.vertices().as_slice()[0].to_array().map(f64::to_bits);
        assert_eq!(actual, expected, "cycle {cycle}");
    }
}

#[test]
fn repeated_roundtrips_preserve_geometry_on_the_original_grid() {
    let input = quantized_triangle(
        [0.0001; 3],
        [442_464.879, 5_482_614.692, 310.19],
        [[0, 0, 0], [4, 0, 0], [0, 20, 0]],
    );
    let mut bytes = serde_json::to_vec(&input).unwrap();

    for cycle in 1..=100 {
        bytes = write_bytes(&read_model_bytes(&bytes));
        let output: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(output, input, "cycle {cycle}");
    }
}

/// Writing on a coarser grid can round two distinct vertices to the same point.
///
/// The test reads the triangle with a grid spacing of `0.0001`, then changes
/// the output spacing to `0.001` while keeping the same origin. The spacing
/// change leaves the vertices' world-space positions intact until the write.
/// The writer subtracts the origin, divides by the new spacing, and rounds
/// each component to the nearest integer.
///
/// | Input vertex | Offset from the origin | Offset divided by `0.001` | Output vertex |
/// | --- | --- | --- | --- |
/// | `[0, 0, 0]` | `[0, 0, 0]` | `[0, 0, 0]` | `[0, 0, 0]` |
/// | `[4, 0, 0]` | `[0.0004, 0, 0]` | `[0.4, 0, 0]` | `[0, 0, 0]` |
/// | `[0, 20, 0]` | `[0, 0.002, 0]` | `[0, 2, 0]` | `[0, 2, 0]` |
///
/// The boundary still references vertices `0`, `1`, and `2`. Vertices `0`
/// and `1` now share a location, leaving a zero-length edge.
#[test]
fn writing_on_a_coarser_grid_can_collapse_a_triangle_edge() {
    let mut expected = quantized_triangle(
        [0.0001; 3],
        [442_464.879, 5_482_614.692, 310.19],
        [[0, 0, 0], [4, 0, 0], [0, 20, 0]],
    );
    let mut model = read_model_str(&expected.to_string());
    let coarse_scale = [0.001; 3];
    model.transform_mut().set_scale(coarse_scale);

    expected["transform"]["scale"] = json!(coarse_scale);
    expected["vertices"] = json!([[0, 0, 0], [0, 0, 0], [0, 2, 0]]);
    assert_eq!(write_value(&model), expected);
}

/// Verify that an off-grid vertex edit snaps once on a fixed grid.
///
/// Each scale starts with the same world-space triangle for its CRS. After
/// reading, the test moves vertex `1` toward vertex `0` along the first axis,
/// leaving a gap of 4.37 mm in EPSG:4978 or `4.37e-8` degrees of latitude in
/// EPSG:4979. The scale and translation stay fixed throughout each case.
///
/// The edited vertex is `0.437`, `4.37`, or `43.7` grid steps from the origin,
/// depending on the scale. The first write rounds those to `0`, `4`, or `44`.
/// Only `0` coincides with vertex `0` and collapses the edge. The test checks
/// the first-axis snap error against half a grid step with floating-point
/// slack, then checks that 100 subsequent read/write cycles reproduce the
/// bytes from the first write.
#[test]
fn off_grid_vertex_edit_snaps_once_at_each_crs_scale() {
    let coordinate_systems = [
        // EPSG:4978 uses metres for all three geocentric axes.
        (
            4978,
            [3_900_000.0, 300_000.0, 5_000_000.0],
            [0.01; 3],
            0.00437,
        ),
        // EPSG:4979 uses degrees for latitude and longitude and metres for height.
        (4979, [52.0, 4.0, 100.0], [1e-7, 1e-7, 0.01], 4.37e-8),
    ];

    for (epsg, origin, coarse_scale, edited_x_offset) in coordinate_systems {
        let edited_x = origin[0] + edited_x_offset;
        let floating_point_slack = f64::abs(origin[0]) * f64::EPSILON;

        // The initial offsets are the same in world space at all three scales.
        for (divisor, initial_index, snapped_x_index) in
            [(1.0, 2, 0), (10.0, 20, 4), (100.0, 200, 44)]
        {
            let scale = coarse_scale.map(|step| step / divisor);
            let mut input = quantized_triangle(
                scale,
                origin,
                [
                    [0, 0, 0],
                    [initial_index, 0, 0],
                    [0, initial_index, initial_index],
                ],
            );
            input["metadata"] = json!({
                "referenceSystem": format!("https://www.opengis.net/def/crs/EPSG/0/{epsg}")
            });
            let mut model = read_model_str(&input.to_string());
            let vertex = &mut model.vertices_mut().as_mut_slice()[1];
            *vertex = RealWorldCoordinate::new(edited_x, vertex.y(), vertex.z());

            let case = format!("EPSG:{epsg}, scale {scale:?}");
            let snapped_bytes = write_bytes(&model);
            let snapped: Value = serde_json::from_slice(&snapped_bytes).unwrap();
            input["vertices"][1] = json!([snapped_x_index, 0, 0]);
            assert_eq!(snapped, input, "first write for {case}");

            let snapped_model = read_model_bytes(&snapped_bytes);
            let snap_error = (snapped_model.vertices().as_slice()[1].x() - edited_x).abs();
            assert!(
                snap_error > floating_point_slack,
                "edit was on-grid for {case}"
            );
            assert!(
                snap_error <= scale[0] / 2.0 + floating_point_slack,
                "snap error {snap_error} exceeds half a grid step for {case}"
            );

            let mut bytes = snapped_bytes.clone();
            for cycle in 1..=100 {
                bytes = write_bytes(&read_model_bytes(&bytes));
                assert_eq!(bytes, snapped_bytes, "cycle {cycle} for {case}");
            }
        }
    }
}

/// A round trip can collapse an edge even when the transform stays fixed.
///
/// The first two vertices have integer X coordinates of `0` and `1`. With an
/// X scale of `1e-11` and translation of `1_000_000`, their exact world-space X
/// coordinates are `1_000_000` and `1_000_000.00000000001`. Adjacent `f64`
/// values near `1_000_000` are about `1.16e-10` apart. The difference is below
/// half that spacing, so both X coordinates round to the same `f64` on read.
///
/// On write, subtracting the translation and dividing by the scale gives `0`
/// for both X coordinates. The triangle still references three vertex indices,
/// but two now point to the same location, leaving a zero-length edge. The
/// precision loss occurs during the coordinate transform, before JSON serialization.
#[test]
fn roundtrip_can_collapse_an_edge_below_world_coordinate_precision() {
    let mut expected = quantized_triangle(
        [1e-11, 0.001, 0.001],
        [1_000_000.0, 0.0, 0.0],
        [[0, 0, 0], [1, 0, 0], [0, 2, 0]],
    );
    let model = read_model_str(&expected.to_string());
    let vertices = model.vertices().as_slice();
    assert_eq!(vertices[0].x().to_bits(), vertices[1].x().to_bits());

    expected["vertices"][1] = json!([0, 0, 0]);
    assert_eq!(write_value(&model), expected);
}

#[test]
fn read_feature_stream_materializes_models_from_header_and_features() {
    let input = concat!(
        r#"{"type":"CityJSON","version":"2.0","transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},"metadata":{"title":"base-root"},"CityObjects":{},"vertices":[]}"#,
        "\n",
        r#"{"type":"CityJSONFeature","id":"building-1","CityObjects":{"building-1":{"type":"Building","geometry":[{"type":"MultiSurface","lod":"0","boundaries":[[[0,1,2]]]}]}},"vertices":[[0,0,0],[2,0,0],[1,0,0]]}"#,
        "\n"
    );

    let mut reader =
        read_feature_stream(Cursor::new(input.as_bytes()), &ReadOptions::default()).unwrap();
    let model = reader.next().unwrap().unwrap();
    let written = write_value(&model);

    assert_eq!(written["metadata"]["title"], "base-root");
    assert_eq!(written["id"], "building-1");
    assert_eq!(
        written["vertices"],
        json!([[0, 0, 0], [2, 0, 0], [1, 0, 0]])
    );
    assert!(reader.next().is_none());
}

#[test]
fn read_feature_stream_rejects_duplicate_cityobject_ids() {
    let input = concat!(
        r#"{"type":"CityJSON","version":"2.0","transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},"CityObjects":{},"vertices":[]}"#,
        "\n",
        r#"{"type":"CityJSONFeature","id":"building-1","CityObjects":{"building-1":{"type":"Building"}},"vertices":[]}"#,
        "\n",
        r#"{"type":"CityJSONFeature","id":"building-2","CityObjects":{"building-1":{"type":"Building"}},"vertices":[]}"#,
        "\n"
    );

    let mut reader =
        read_feature_stream(Cursor::new(input.as_bytes()), &ReadOptions::default()).unwrap();
    assert!(reader.next().unwrap().is_ok());
    let error = reader.next().unwrap().unwrap_err();
    assert!(error.to_string().contains("duplicate CityObject id"));
}

#[test]
fn append_accepts_mismatched_transforms_and_clears_the_result() {
    let mut left = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform": {
                "scale": [1.0, 1.0, 1.0],
                "translate": [0.0, 0.0, 0.0]
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let right = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform": {
                "scale": [2.0, 2.0, 2.0],
                "translate": [10.0, 0.0, 0.0]
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );

    append(&mut left, &right).expect("append should accept mismatched transforms");

    assert!(left.transform().is_none());
    assert!(write_value(&left).get("transform").is_none());
}

#[test]
fn write_feature_stream_writes_header_and_features() {
    let base = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.25,0.5,1.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "title": "base-root"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let feature = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-1",
            "CityObjects": {
                "building-1": {
                    "type": "Building",
                    "geometry": [{
                        "type": "MultiPoint",
                        "boundaries": [0]
                    }]
                }
            },
            "vertices": [[10, 20, 30]]
        })
        .to_string(),
        &base,
    )
    .unwrap();

    let mut output = Vec::new();
    let report =
        write_feature_stream(&mut output, [feature], &CityJsonSeqWriteOptions::default()).unwrap();
    let items = stream_items(&output);

    assert_eq!(report.feature_count, 1);
    assert_eq!(Some(&report.transform), base.transform());
    assert_eq!(items[0]["type"], "CityJSON");
    assert_eq!(items[0]["metadata"]["title"], "base-root");
    assert_eq!(
        items[0]["transform"],
        json!({"scale": [0.25, 0.5, 1.0], "translate": [10.0, 20.0, 30.0]})
    );
    assert_eq!(items[1]["type"], "CityJSONFeature");
    assert_eq!(items[1]["id"], "building-1");
    assert_eq!(items[1]["vertices"], json!([[10, 20, 30]]));
}

#[test]
fn write_feature_stream_default_derives_grid_after_clearing_transform() {
    let mut base = read_model_str(
        r#"{
            "type":"CityJSON",
            "version":"2.0",
            "transform":{"scale":[0.025,0.5,0.125],"translate":[2.0,20.0,3.125]},
            "CityObjects":{},
            "vertices":[]
        }"#,
    );
    let mut feature = read_feature_with_base_str(
        r#"{
            "type":"CityJSONFeature",
            "id":"f1",
            "CityObjects":{"f1":{"type":"Building","geometry":[{"type":"MultiPoint","boundaries":[0,1]}]}},
            "vertices":[[4,2,0],[0,0,8]]
        }"#,
        &base,
    )
    .unwrap();
    // Export from world coordinates after discarding the original grid.
    base.clear_transform();
    feature.clear_transform();
    let options = CityJsonSeqWriteOptions::default();

    let mut derived = Vec::new();
    let mut explicit_base = Vec::new();
    write_feature_stream(&mut derived, [feature.clone()], &options).unwrap();
    write_feature_stream_with_base(&mut explicit_base, &base, [feature], &options).unwrap();

    for output in [derived, explicit_base] {
        let items = stream_items(&output);
        assert_eq!(
            items[0]["transform"],
            json!({"scale": [0.0001, 0.0001, 0.0001], "translate": [2.0, 20.0, 3.125]})
        );
        assert_eq!(
            items[1]["vertices"],
            json!([[1000, 10000, 0], [0, 0, 10000]])
        );
    }
}

#[test]
fn write_feature_stream_default_uses_zero_origin_for_empty_extent() {
    let mut output = Vec::new();
    let report =
        write_feature_stream(&mut output, [], &CityJsonSeqWriteOptions::default()).unwrap();

    assert!(report.geographical_extent.is_none());
    let items = stream_items(&output);
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["transform"],
        json!({"scale": [0.0001, 0.0001, 0.0001], "translate": [0.0, 0.0, 0.0]})
    );
}

#[test]
fn write_feature_stream_rejects_incompatible_root_state() {
    let base_a = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "title": "base-a"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let base_b = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "title": "base-b"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let feature_a = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-1",
            "CityObjects": {
                "building-1": {
                    "type": "Building"
                }
            },
            "vertices": []
        })
        .to_string(),
        &base_a,
    )
    .unwrap();
    let feature_b = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-2",
            "CityObjects": {
                "building-2": {
                    "type": "Building"
                }
            },
            "vertices": []
        })
        .to_string(),
        &base_b,
    )
    .unwrap();

    let error = write_feature_stream(
        Vec::new(),
        [feature_a, feature_b],
        &CityJsonSeqWriteOptions {
            transform: FeatureStreamTransform::Explicit(Transform::new()),
            ..CityJsonSeqWriteOptions::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("incompatible root state"));
}

#[test]
fn write_feature_stream_with_base_accepts_incompatible_feature_metadata() {
    let output_base = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.25,0.5,2.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "title": "tile-debug-stream"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let base_a = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.125,0.25,1.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "identifier": "0",
                "referenceSystem": "EPSG:7415"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let base_b = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[2.0,2.0,2.0],"translate":[14.0,22.0,32.0]},
            "metadata": {
                "identifier": "13",
                "referenceSystem": "EPSG:7415"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let feature_a = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-1",
            "CityObjects": {
                "building-1": {
                    "type": "Building",
                    "geometry": [{"type":"MultiPoint","boundaries":[0]}]
                }
            },
            "vertices": [[3,3,3]]
        })
        .to_string(),
        &base_a,
    )
    .unwrap();
    let feature_b = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-2",
            "CityObjects": {
                "building-2": {
                    "type": "Building",
                    "geometry": [{"type":"MultiPoint","boundaries":[0]}]
                }
            },
            "vertices": [[1,1,1]]
        })
        .to_string(),
        &base_b,
    )
    .unwrap();

    let mut output = Vec::new();
    let report = write_feature_stream_with_base(
        &mut output,
        &output_base,
        [feature_a, feature_b],
        &CityJsonSeqWriteOptions::default(),
    )
    .unwrap();
    let items = stream_items(&output);

    assert_eq!(report.feature_count, 2);
    assert_eq!(Some(&report.transform), output_base.transform());
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["metadata"]["title"], "tile-debug-stream");
    assert_eq!(
        items[0]["transform"],
        json!({"scale": [0.25, 0.5, 2.0], "translate": [10.0, 20.0, 30.0]})
    );
    assert!(items[0]["metadata"].get("identifier").is_none());
    assert_eq!(items[1]["id"], "building-1");
    assert_eq!(items[2]["id"], "building-2");
    assert_eq!(items[1]["vertices"], json!([[2, 2, 2]]));
    assert_eq!(items[2]["vertices"], json!([[24, 8, 2]]));
}

#[test]
fn write_feature_stream_preserves_feature_local_ids() {
    let base = read_model_str(
        &json!({
            "type": "CityJSON",
            "version": "2.0",
            "transform":{"scale":[0.5,0.5,1.0],"translate":[10.0,20.0,30.0]},
            "metadata": {
                "title": "base-root"
            },
            "CityObjects": {},
            "vertices": []
        })
        .to_string(),
    );
    let feature_a = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-1",
            "CityObjects": {
                "building-1": {
                    "type": "Building"
                }
            },
            "vertices": []
        })
        .to_string(),
        &base,
    )
    .unwrap();
    let feature_b = read_feature_with_base_str(
        &json!({
            "type": "CityJSONFeature",
            "id": "building-2",
            "CityObjects": {
                "building-2": {
                    "type": "Building"
                }
            },
            "vertices": []
        })
        .to_string(),
        &base,
    )
    .unwrap();

    let mut output = Vec::new();
    write_feature_stream(
        &mut output,
        [feature_a, feature_b],
        &CityJsonSeqWriteOptions {
            transform: FeatureStreamTransform::Explicit(Transform::new()),
            ..CityJsonSeqWriteOptions::default()
        },
    )
    .unwrap();

    let items = stream_items(&output);
    assert_eq!(items[1]["id"], "building-1");
    assert_eq!(items[2]["id"], "building-2");
}

conformance_roundtrip_tests!(
    assert_eq_roundtrip;
    appearance_complete,
    cityobject_complete,
    cityobject_extended,
    cityobject_all_types,
    coordinates_precision_ecef,
    coordinates_precision_local,
    coordinates_precision_stateplane,
    coordinates_precision_utm,
    coordinates_precision_wgs84,
    coordinates_precision_worst,
    geometry_instance,
    geometry_material_solid,
    geometry_material_multisolid,
    geometry_material_multisurface,
    geometry_texture_solid,
    geometry_texture_multisolid,
    geometry_texture_multisurface,
    geometry_semantics_solid,
    geometry_semantics_multisolid,
    geometry_semantics_multisurface,
    geometry_semantics_multilinestring,
    geometry_semantics_multipoint,
    cityjson_extended,
    cityjsonfeature_minimal,
    cityjson_fake_complete,
    cityjson_minimal,
    metadata_complete,
    metadata_extra_properties,
    semantic_all_types,
    semantic_complete,
    semantic_extended,
    vertices,
    extension,
);
