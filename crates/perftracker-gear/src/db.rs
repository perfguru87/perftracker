//! Short forms of the queries of the secure ORM. Every one of them is limited to the scope of the request
use sea_orm::sea_query::{Expr, ExprTrait, Func, SelectStatement, SimpleExpr};
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, Condition, EntityTrait, FromQueryResult, IdenStatic, IntoActiveModel, Iterable, Order,
    PrimaryKeyToColumn, QuerySelect, TryGetableMany, Value,
};
use toolkit_db::secure::{
    AccessScope, DBRunner, ScopableEntity, ScopeError, Scoped, SecureDeleteExt, SecureEntityExt, SecureInsertExt, SecureSelect,
    SecureUpdateExt, secure_insert, secure_insert_many,
};
use uuid::Uuid;

use crate::entity::tenant;
use crate::error::Res;

/// Any table that has the column `tenant_id`, or a table of the users
pub trait Table:
    ScopableEntity
    + EntityTrait<Column: ColumnTrait + Copy + Send + Sync, Model: IntoActiveModel<Self::ActiveModel> + Send + Sync, ActiveModel: Send>
{
}
impl<E> Table for E where
    E: ScopableEntity
        + EntityTrait<Column: ColumnTrait + Copy + Send + Sync, Model: IntoActiveModel<E::ActiveModel> + Send + Sync, ActiveModel: Send>
{
}

/// A connection or a transaction, with the rights of the user who sent the request
pub struct Q<'a, R: DBRunner> {
    pub run: &'a R,
    pub scope: &'a AccessScope,
    /// New rows belong to it
    pub tenant: Uuid,
}

impl<R: DBRunner> Clone for Q<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R: DBRunner> Copy for Q<'_, R> {}

/// The secure ORM reads only structures. This one makes a tuple of the columns in their order
struct Row<T>(T);

impl<T: TryGetableMany> FromQueryResult for Row<T> {
    fn from_query_result(res: &sea_orm::QueryResult, _: &str) -> Result<Self, sea_orm::DbErr> {
        res.try_get_many_by_index().map(Row)
    }
}

pub fn pk<E: EntityTrait>() -> E::Column {
    E::PrimaryKey::iter().next().expect("a primary key").into_column()
}

impl<R: DBRunner> Q<'_, R> {
    pub fn find<E: Table>(&self, cond: Condition) -> SecureSelect<E, Scoped> {
        E::find().secure().scope_with(self.scope).filter(cond)
    }

    pub async fn all<E: Table>(&self, cond: Condition, order: &[(E::Column, Order)]) -> Res<Vec<E::Model>> {
        let mut query = self.find::<E>(cond);
        for (col, order) in order {
            query = query.order_by(*col, order.clone());
        }
        Ok(query.all(self.run).await?)
    }

    pub async fn first<E: Table>(&self, cond: Condition, col: E::Column, order: Order) -> Res<Option<E::Model>> {
        Ok(self.find::<E>(cond).order_by(col, order).limit(1).all(self.run).await?.pop())
    }

    pub async fn get<E: Table>(&self, id: i64) -> Res<Option<E::Model>> {
        Ok(self.find::<E>(Condition::all().add(pk::<E>().eq(int4(id)))).one(self.run).await?)
    }

    pub async fn count<E: Table>(&self, cond: Condition) -> Res<u64> {
        let rows: Vec<(i64,)> = self.columns::<E, _>(cond, |q| q.column_as(Expr::col(pk::<E>().as_column_ref()).count(), "n")).await?;
        Ok(rows.first().map_or(0, |r| r.0 as u64))
    }

    /// Only the columns that `project` adds
    pub async fn models<E: Table, T: FromQueryResult + Send + Sync>(
        &self,
        cond: Condition,
        project: impl FnOnce(sea_orm::Select<E>) -> sea_orm::Selector<sea_orm::SelectModel<T>>,
    ) -> Res<Vec<T>> {
        Ok(self.find::<E>(cond).project_all(self.run, |q| project(q.select_only())).await?)
    }

    /// The same as tuples
    pub async fn columns<E: Table, T: TryGetableMany + Send + Sync>(
        &self,
        cond: Condition,
        project: impl FnOnce(sea_orm::Select<E>) -> sea_orm::Select<E>,
    ) -> Res<Vec<T>> {
        let rows: Vec<Row<T>> = self.find::<E>(cond).project_all(self.run, |q| project(q.select_only()).into_model()).await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    fn with_tenant<E: Table>(&self, mut am: E::ActiveModel) -> E::ActiveModel {
        if let Some(col) = E::SCOPE.tenant()
            && am.get(col).is_not_set()
        {
            am.set(col, Value::Uuid(Some(self.tenant)));
        }
        am
    }

    /// PostgreSQL has no such characters, and its error would look like a failure of the server
    fn check<E: Table>(am: &E::ActiveModel) -> Res<()> {
        let wrong = |v: Value| matches!(v, Value::String(Some(text)) if !crate::py::is_storable(&text));
        if E::Column::iter().any(|col| am.get(col).into_value().is_some_and(wrong)) {
            return Err(crate::error::Error::Value("a text can't have NUL characters and halves of surrogate pairs".into()));
        }
        Ok(())
    }

    pub async fn insert<E: Table>(&self, am: E::ActiveModel) -> Res<E::Model>
    where
        E::ActiveModel: Clone,
    {
        Self::check::<E>(&am)?;
        let am = self.with_tenant::<E>(am);
        if !crate::dbtypes::is_sqlite() {
            return Ok(secure_insert::<E>(am, self.scope, self.run).await?);
        }
        // `RETURNING CAST(duration AS text)` has no name of the column there, so the row is read in another way
        use sea_orm::sea_query::IntoValueTuple;
        let new = E::insert(am.clone()).secure().scope_with_model(self.scope, &am)?.exec(self.run).await?.last_insert_id;
        let Some(id) = new.into_value_tuple().into_iter().next() else { return Err(anyhow::anyhow!("no key of the new row").into()) };
        let row = self.find::<E>(Condition::all().add(pk::<E>().eq(id))).one(self.run).await?;
        row.ok_or_else(|| anyhow::anyhow!("the new row has disappeared").into())
    }

    pub async fn insert_many<E: Table>(&self, rows: Vec<E::ActiveModel>) -> Res<()> {
        rows.iter().try_for_each(Self::check::<E>)?;
        let rows = rows.into_iter().map(|am| self.with_tenant::<E>(am)).collect();
        Ok(secure_insert_many::<E>(rows, self.scope, self.run).await?)
    }

    /// Does nothing if there is a row with the same unique columns
    pub async fn insert_or_ignore<E: Table>(&self, am: E::ActiveModel, unique: &[E::Column]) -> Res<()>
    where
        E::ActiveModel: Clone,
    {
        let am = self.with_tenant::<E>(am);
        let conflict = sea_orm::sea_query::OnConflict::columns(unique.iter().copied()).do_nothing().to_owned();
        match E::insert(am.clone()).secure().scope_with_model(self.scope, &am)?.on_conflict_raw(conflict).exec(self.run).await {
            Ok(_) | Err(ScopeError::Db(sea_orm::DbErr::RecordNotInserted)) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes the values that are set in the model. The key and the tenant never change. Returns the number of rows
    pub async fn update<E: Table>(&self, am: E::ActiveModel, cond: Condition) -> Res<u64> {
        Self::check::<E>(&am)?;
        let mut query = E::update_many().secure().scope_with(self.scope);
        let mut empty = true;
        for col in E::Column::iter() {
            if col.as_str() == pk::<E>().as_str() || col.as_str() == "tenant_id" {
                continue;
            }
            if let ActiveValue::Set(value) = am.get(col) {
                query = query.col_expr(col, col.save_as(Expr::val(value)));
                empty = false;
            }
        }
        if empty {
            return Ok(0);
        }
        Ok(query.filter(cond).exec(self.run).await?.rows_affected)
    }

    /// Writes all columns of the row except `skip`
    pub async fn save<E: Table>(&self, model: E::Model, skip: &[&str]) -> Res<()> {
        let mut am = model.into_active_model();
        let Some(id) = am.get(pk::<E>()).into_value() else { return Ok(()) };
        for col in E::Column::iter() {
            if !skip.contains(&col.as_str()) {
                am.reset(col);
            }
        }
        self.update::<E>(am, Condition::all().add(pk::<E>().eq(id))).await?;
        Ok(())
    }

    pub async fn delete<E: Table>(&self, cond: Condition) -> Res<u64> {
        Ok(E::delete_many().secure().scope_with(self.scope).filter(cond).exec(self.run).await?.rows_affected)
    }

    /// `SELECT column FROM table WHERE condition`, for the conditions like `id IN (...)`
    pub fn select<E: Table>(&self, col: E::Column, cond: Condition) -> SelectStatement {
        use sea_orm::QueryTrait;
        self.find::<E>(cond).into_inner().select_only().column(col).into_query()
    }

    /// Lets only one transaction at a time create the job with this uuid.
    /// Returns false if `wait` is false, and another transaction has the lock
    pub async fn lock_job_uuid(&self, uuid: crate::dbtypes::Uuid, wait: bool) -> Res<bool> {
        if crate::dbtypes::is_sqlite() {
            return Ok(true); // its transactions that can write go one by one, see 'transaction_mode'
        }
        let key = (uuid.as_u128() % (1 << 63)) as i64;
        // This table has a row for each tenant, so the function is called exactly once
        let call = if wait { Func::cust("pg_advisory_xact_lock").arg(key) } else { Func::cust("pg_try_advisory_xact_lock").arg(key) };
        let rows: Vec<(String,)> = self
            .columns::<tenant::Entity, _>(Condition::all().add(tenant::Column::Id.eq(self.tenant)), |q| {
                q.column_as(SimpleExpr::from(call).cast_as("text"), "locked")
            })
            .await?;
        match rows.first() {
            Some((ret,)) => Ok(wait || ret == "true"),
            None => Err(crate::error::Error::Denied(format!("the tenant {} is unknown", self.tenant))),
        }
    }
}

/// The id columns are 32-bit. sqlx prepares a query once for its text, with the types of the first values, so a query
/// must never get an i64 one time and an i32 another time. A number that is too big is not an id of anything
pub fn int4(id: i64) -> i32 {
    i32::try_from(id).unwrap_or(if id < 0 { i32::MIN } else { i32::MAX })
}

pub fn all_of() -> Condition {
    Condition::all()
}

/// `column__icontains` of Django
pub fn contains(col: impl ColumnTrait, text: &str) -> SimpleExpr {
    contains_in(Expr::col(col.as_column_ref()), text)
}

pub fn contains_in(col: Expr, text: &str) -> SimpleExpr {
    let mut pattern = String::from("%");
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('%');
    let text = col.cast_as("text");
    if crate::dbtypes::is_sqlite() {
        // LIKE of SQLite ignores the case of the Latin letters, and has no escape character by default
        return text.like(sea_orm::sea_query::LikeExpr::new(pattern).escape('\\'));
    }
    // PostgreSQL makes both sides upper case, its rules can be different from the ones of Rust
    Func::upper(text).binary(sea_orm::sea_query::BinOper::Like, Func::upper(Expr::val(pattern)))
}

/// The ids as one array. Not `is_in()` for a long list in a table with an index by tenant: it makes a parameter for each id, and
/// PostgreSQL makes one plan for all tenants. Then it takes 1,000 ids for more work than all rows of an average tenant, and
/// compares every row of a large tenant with every id
pub fn is_any(col: impl ColumnTrait, ids: impl IntoIterator<Item = i32>) -> SimpleExpr {
    if crate::dbtypes::is_sqlite() { col.is_in(ids) } else { col.eq_any(ids) }
}

/// Not `is_in()`: it makes a parameter for each id
pub fn in_select(col: impl ColumnTrait, query: SelectStatement) -> SimpleExpr {
    Expr::col(col.as_column_ref()).in_subquery(query)
}

pub use sea_orm::ActiveValue::{NotSet, Set};
