// 职责：共享历史素材库兼容测试所用的合成 SQLite 表结构。
// 输入：无；测试自行填充记录。
// 输出：用于预览、应用和扫描回归的最小表集合。
pub const DDL: &str = "
CREATE TABLE bf_file(id INTEGER PRIMARY KEY, name TEXT, pid INTEGER, is_hide INTEGER DEFAULT 0,
    is_link INTEGER DEFAULT 0, file_size INTEGER, ctime INTEGER, mtime INTEGER, md5 TEXT,
    tid INTEGER, born INTEGER, ttid INTEGER);
CREATE TABLE bf_folder(id INTEGER PRIMARY KEY, born INTEGER, pid INTEGER, name TEXT, desc TEXT,
    cover_tid INTEGER, hide INTEGER DEFAULT 0, seq REAL, color INTEGER, is_recycle INTEGER DEFAULT 0);
CREATE TABLE bf_material_v2(file_id INTEGER PRIMARY KEY, width INTEGER, height INTEGER, is_recycle INTEGER);
CREATE TABLE bf_material_userdata(file_id INTEGER PRIMARY KEY, note TEXT, score INTEGER, color INTEGER);
CREATE TABLE bf_tag_v2(id INTEGER PRIMARY KEY, name TEXT, pid INTEGER, seq REAL, color INTEGER);
CREATE TABLE bf_tag_join_file(file_id INTEGER, tag_id INTEGER);
";
