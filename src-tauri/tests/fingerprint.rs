// 职责：独立核对 fp1 小文件、采样边界和大文件的固定测试向量。
// 输入：临时文件及由 Python hashlib/struct 独立计算的参考摘要。
// 输出：小文件、头尾采样和长度敏感性的回归断言。
use clipex_lib::media::fast_fingerprint;
use std::fs;

#[test]
fn fp1_small_and_exact_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample");
    fs::write(&file, b"abc").unwrap();
    assert_eq!(
        fast_fingerprint(&file).unwrap(),
        "fp1:b057bf7e397f076f0863695fc5908f8c34b8713617efcf9b9f7f28c0737a27eb"
    );
    fs::write(&file, vec![b'X'; 128 * 1024]).unwrap();
    assert_eq!(
        fast_fingerprint(&file).unwrap(),
        "fp1:9e762d16a1748cb1e45ada8064d310c8a004acc7e56c90c1356a89548b3ab312"
    );
}

#[test]
fn fp1_large_ignores_unsampled_middle_but_not_length_or_ends() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample");
    let mut bytes = vec![b'X'; 64 * 1024];
    bytes.extend_from_slice(b"middle");
    bytes.extend_from_slice(&vec![b'Y'; 64 * 1024]);
    let reference = "fp1:7f45272b48ba00ffe82b864d2dfeb64a480b5cd28c52a4a0c18e5fc7b49dc871";
    fs::write(&file, &bytes).unwrap();
    assert_eq!(fast_fingerprint(&file).unwrap(), reference);
    bytes[64 * 1024] = b'M';
    fs::write(&file, &bytes).unwrap();
    assert_eq!(fast_fingerprint(&file).unwrap(), reference);
    bytes[0] = b'Z';
    fs::write(&file, &bytes).unwrap();
    assert_ne!(fast_fingerprint(&file).unwrap(), reference);
    bytes[0] = b'X';
    bytes.insert(64 * 1024, b'!');
    fs::write(&file, &bytes).unwrap();
    assert_eq!(
        fast_fingerprint(&file).unwrap(),
        "fp1:7ad1d2ca0cc678a3eac31ee3832d2dddf9ad39eaf20512b6ff17e88655a6e622"
    );
}
