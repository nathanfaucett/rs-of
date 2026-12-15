#![cfg(all(feature = "in-memory", feature = "sql"))]

use futures::executor::block_on;
use ofdb_sql::{Database, QueryParams, Row, Value};

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one embedded fixture covers aggregate and scalar execution semantics"
)]
fn max_and_scalar_subqueries_execute_in_embedded_sql() {
    block_on(async {
        let client = Database::in_memory().client();
        client
            .execute_sql(
                "CREATE TABLE metrics (id INTEGER PRIMARY KEY, category TEXT, score INTEGER); \
                 INSERT INTO metrics VALUES \
                    (1, 'a', 10), (2, 'a', 30), (3, 'b', 20), (4, 'b', NULL), (5, 'c', NULL); \
                 CREATE TABLE float_metrics (id INTEGER PRIMARY KEY, category TEXT, score FLOAT); \
                 CREATE TABLE maxima (id INTEGER PRIMARY KEY); \
                 INSERT INTO maxima VALUES (30)",
                None,
            )
            .await
            .expect("create aggregate fixture");
        let floats = QueryParams::Positional(vec![
            Value::Float(-1.0),
            Value::Float(1.0),
            Value::Float(-3.0),
            Value::Float(-2.0),
        ]);
        client
            .execute_sql(
                "INSERT INTO float_metrics VALUES \
                    (1, 'a', $1), (2, 'a', $2), (3, 'b', $3), (4, 'b', $4)",
                Some(&floats),
            )
            .await
            .expect("insert floating-point fixture");

        let maximum = client
            .execute_sql("SELECT MAX(score) FROM metrics", None)
            .await
            .expect("global MAX");
        assert_eq!(maximum[0].rows, vec![Row::new(vec![Value::Integer(30)])]);

        let float_maximum = client
            .execute_sql("SELECT MAX(score) FROM float_metrics", None)
            .await
            .expect("floating-point MAX uses numeric order");
        assert_eq!(
            float_maximum[0].rows,
            vec![Row::new(vec![Value::Float(1.0)])]
        );
        let float_groups = client
            .execute_sql(
                "SELECT category, MAX(score) FROM float_metrics GROUP BY category ORDER BY category",
                None,
            )
            .await
            .expect("grouped floating-point MAX");
        assert_eq!(
            float_groups[0].rows,
            vec![
                Row::new(vec![Value::from("a"), Value::Float(1.0)]),
                Row::new(vec![Value::from("b"), Value::Float(-2.0)]),
            ]
        );
        let distinct = client
            .execute_sql(
                "SELECT DISTINCT MAX(score) FROM metrics; SELECT DISTINCT COUNT(*) FROM metrics",
                None,
            )
            .await
            .expect("DISTINCT applies after aggregate evaluation");
        assert_eq!(distinct[0].rows, maximum[0].rows);
        assert_eq!(distinct[1].rows, vec![Row::new(vec![Value::Integer(5)])]);

        let grouped = client
            .execute_sql(
                "SELECT category, MAX(score) FROM metrics GROUP BY category ORDER BY category",
                None,
            )
            .await
            .expect("grouped MAX");
        assert_eq!(
            grouped[0].rows,
            vec![
                Row::new(vec![Value::from("a"), Value::Integer(30)]),
                Row::new(vec![Value::from("b"), Value::Integer(20)]),
                Row::new(vec![Value::from("c"), Value::Null]),
            ]
        );
        let having = client
            .execute_sql(
                "SELECT category, MAX(score) FROM metrics GROUP BY category \
                    HAVING COUNT(*) > 1 ORDER BY category",
                None,
            )
            .await
            .expect("grouped MAX with HAVING COUNT");
        assert_eq!(having[0].rows, grouped[0].rows[..2]);

        let join = client
            .execute_sql(
                "SELECT metrics.id FROM metrics INNER JOIN maxima ON maxima.id = \
                    (SELECT MAX(score) FROM metrics)",
                None,
            )
            .await
            .expect("scalar subquery in JOIN ON");
        assert_eq!(join[0].rows.len(), 5);
        assert!(join[0].rows.contains(&Row::new(vec![Value::Integer(2)])));

        let scalar = client
            .execute_sql(
                "SELECT id FROM metrics WHERE category = 'b' AND score = \
                    (SELECT MAX(score) FROM metrics WHERE category = 'b')",
                None,
            )
            .await
            .expect("scalar MAX in a compound predicate");
        assert_eq!(scalar[0].rows, vec![Row::new(vec![Value::Integer(3)])]);

        let empty = client
            .execute_sql(
                "SELECT id FROM metrics WHERE score = \
                    (SELECT MAX(score) FROM metrics WHERE category = 'missing')",
                None,
            )
            .await
            .expect("empty scalar subquery produces NULL");
        assert_eq!(empty[0].rows, [] as [Row; 0]);

        let error = client
            .execute_sql(
                "SELECT id FROM metrics WHERE id = (SELECT id FROM metrics)",
                None,
            )
            .await
            .expect_err("scalar subqueries reject multiple rows");
        assert!(error.message.contains("more than one row"), "{error}");

        let updated = client
            .execute_sql(
                "UPDATE metrics SET score = \
                    (SELECT MAX(score) FROM metrics WHERE category = 'a') \
                    WHERE id = 3 RETURNING score",
                None,
            )
            .await
            .expect("scalar subquery in UPDATE");
        assert_eq!(updated[0].rows, vec![Row::new(vec![Value::Integer(30)])]);

        let deleted = client
            .execute_sql(
                "DELETE FROM metrics WHERE id = \
                    (SELECT id FROM metrics WHERE score = 10) RETURNING id",
                None,
            )
            .await
            .expect("scalar subquery in DELETE");
        assert_eq!(deleted[0].rows, vec![Row::new(vec![Value::Integer(1)])]);
    });
}
