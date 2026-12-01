(module
 (type $0 (func (result i32)))
 (type $1 (func (param i32 i32) (result i32)))
 (type $2 (func))
 (type $3 (func (param i32 i32) (result f32)))
 (type $4 (func (param i32 i32 f32)))
 (type $5 (func (param i32 i32 i32)))
 (type $6 (func (param i32 i32 i32 i32)))
 (type $7 (func (param f32) (result i32)))
 (type $8 (func (param i32 f32 f32 f32) (result i32)))
 (type $9 (func (param i32)))
 (type $10 (func (param i32 f32 f32 f32 f32 f32) (result i32)))
 (import "env" "abort" (func $~lib/builtins/abort (param i32 i32 i32 i32)))
 (global $~lib/rt/stub/offset (mut i32) (i32.const 0))
 (global $assembly/index/data (mut i32) (i32.const 0))
 (global $assembly/index/cellHeads (mut i32) (i32.const 0))
 (global $assembly/index/cellNext (mut i32) (i32.const 0))
 (global $assembly/index/cellStamp (mut i32) (i32.const 0))
 (global $assembly/index/count (mut i32) (i32.const 0))
 (global $assembly/index/stamp (mut i32) (i32.const 1))
 (global $assembly/index/freeList (mut i32) (i32.const 0))
 (global $assembly/index/freeTop (mut i32) (i32.const 0))
 (memory $0 1)
 (data $0 (i32.const 1036) ",")
 (data $0.1 (i32.const 1048) "\02\00\00\00\1c\00\00\00I\00n\00v\00a\00l\00i\00d\00 \00l\00e\00n\00g\00t\00h")
 (data $1 (i32.const 1084) "<")
 (data $1.1 (i32.const 1096) "\02\00\00\00&\00\00\00~\00l\00i\00b\00/\00s\00t\00a\00t\00i\00c\00a\00r\00r\00a\00y\00.\00t\00s")
 (data $2 (i32.const 1148) "<")
 (data $2.1 (i32.const 1160) "\02\00\00\00(\00\00\00A\00l\00l\00o\00c\00a\00t\00i\00o\00n\00 \00t\00o\00o\00 \00l\00a\00r\00g\00e")
 (data $3 (i32.const 1212) "<")
 (data $3.1 (i32.const 1224) "\02\00\00\00\1e\00\00\00~\00l\00i\00b\00/\00r\00t\00/\00s\00t\00u\00b\00.\00t\00s")
 (data $4 (i32.const 1276) "<")
 (data $4.1 (i32.const 1288) "\02\00\00\00$\00\00\00I\00n\00d\00e\00x\00 \00o\00u\00t\00 \00o\00f\00 \00r\00a\00n\00g\00e")
 (export "maxBodies" (func $assembly/index/maxBodies))
 (export "stride" (func $assembly/index/stride))
 (export "dataPtr" (func $assembly/index/dataPtr))
 (export "clear" (func $assembly/index/clear))
 (export "bodyCount" (func $assembly/index/bodyCount))
 (export "alloc" (func $assembly/index/alloc))
 (export "freeEntity" (func $assembly/index/freeEntity))
 (export "impulse" (func $assembly/index/impulse))
 (export "step" (func $assembly/index/step))
 (export "memory" (memory $0))
 (start $~start)
 (func $~lib/staticarray/StaticArray<f32>#__get (param $0 i32) (param $1 i32) (result f32)
  local.get $1
  local.get $0
  i32.const 20
  i32.sub
  i32.load offset=16
  i32.const 2
  i32.shr_u
  i32.ge_u
  if
   i32.const 1296
   i32.const 1104
   i32.const 78
   i32.const 41
   call $~lib/builtins/abort
   unreachable
  end
  local.get $0
  local.get $1
  i32.const 2
  i32.shl
  i32.add
  f32.load
 )
 (func $~lib/staticarray/StaticArray<f32>#__set (param $0 i32) (param $1 i32) (param $2 f32)
  local.get $1
  local.get $0
  i32.const 20
  i32.sub
  i32.load offset=16
  i32.const 2
  i32.shr_u
  i32.ge_u
  if
   i32.const 1296
   i32.const 1104
   i32.const 93
   i32.const 41
   call $~lib/builtins/abort
   unreachable
  end
  local.get $0
  local.get $1
  i32.const 2
  i32.shl
  i32.add
  local.get $2
  f32.store
 )
 (func $~lib/staticarray/StaticArray<i32>#__set (param $0 i32) (param $1 i32) (param $2 i32)
  local.get $1
  local.get $0
  i32.const 20
  i32.sub
  i32.load offset=16
  i32.const 2
  i32.shr_u
  i32.ge_u
  if
   i32.const 1296
   i32.const 1104
   i32.const 93
   i32.const 41
   call $~lib/builtins/abort
   unreachable
  end
  local.get $0
  local.get $1
  i32.const 2
  i32.shl
  i32.add
  local.get $2
  i32.store
 )
 (func $~lib/staticarray/StaticArray<i32>#__get (param $0 i32) (param $1 i32) (result i32)
  local.get $1
  local.get $0
  i32.const 20
  i32.sub
  i32.load offset=16
  i32.const 2
  i32.shr_u
  i32.ge_u
  if
   i32.const 1296
   i32.const 1104
   i32.const 78
   i32.const 41
   call $~lib/builtins/abort
   unreachable
  end
  local.get $0
  local.get $1
  i32.const 2
  i32.shl
  i32.add
  i32.load
 )
 (func $~lib/staticarray/StaticArray<i32>#constructor (result i32)
  (local $0 i32)
  i32.const 16384
  i32.const 5
  call $~lib/rt/stub/__new
  local.tee $0
  i32.const 0
  i32.const 16384
  memory.fill
  local.get $0
 )
 (func $~lib/rt/stub/__new (param $0 i32) (param $1 i32) (result i32)
  (local $2 i32)
  (local $3 i32)
  (local $4 i32)
  (local $5 i32)
  (local $6 i32)
  local.get $0
  i32.const 1073741804
  i32.gt_u
  if
   i32.const 1168
   i32.const 1232
   i32.const 86
   i32.const 30
   call $~lib/builtins/abort
   unreachable
  end
  local.get $0
  i32.const 16
  i32.add
  local.tee $3
  i32.const 1073741820
  i32.gt_u
  if
   i32.const 1168
   i32.const 1232
   i32.const 33
   i32.const 29
   call $~lib/builtins/abort
   unreachable
  end
  global.get $~lib/rt/stub/offset
  i32.const 4
  i32.add
  local.tee $2
  local.get $3
  i32.const 19
  i32.add
  i32.const -16
  i32.and
  i32.const 4
  i32.sub
  local.tee $4
  i32.add
  local.tee $3
  memory.size
  local.tee $5
  i32.const 16
  i32.shl
  i32.const 15
  i32.add
  i32.const -16
  i32.and
  local.tee $6
  i32.gt_u
  if
   local.get $5
   local.get $3
   local.get $6
   i32.sub
   i32.const 65535
   i32.add
   i32.const -65536
   i32.and
   i32.const 16
   i32.shr_u
   local.tee $6
   local.get $5
   local.get $6
   i32.gt_s
   select
   memory.grow
   i32.const 0
   i32.lt_s
   if
    local.get $6
    memory.grow
    i32.const 0
    i32.lt_s
    if
     unreachable
    end
   end
  end
  global.get $~lib/rt/stub/offset
  local.get $3
  global.set $~lib/rt/stub/offset
  local.get $4
  i32.store
  local.get $2
  i32.const 4
  i32.sub
  local.tee $3
  i32.const 0
  i32.store offset=4
  local.get $3
  i32.const 0
  i32.store offset=8
  local.get $3
  local.get $1
  i32.store offset=12
  local.get $3
  local.get $0
  i32.store offset=16
  local.get $2
  i32.const 16
  i32.add
 )
 (func $assembly/index/hashCell (param $0 i32) (param $1 i32) (result i32)
  local.get $0
  i32.const 73856093
  i32.mul
  local.get $1
  i32.const 19349663
  i32.mul
  i32.xor
  local.tee $0
  local.get $0
  i32.const 16
  i32.shr_u
  i32.xor
  i32.const 73244475
  i32.mul
 )
 (func $~start
  (local $0 i32)
  i32.const 1340
  global.set $~lib/rt/stub/offset
  i32.const 163840
  i32.const 4
  call $~lib/rt/stub/__new
  local.tee $0
  i32.const 0
  i32.const 163840
  memory.fill
  local.get $0
  global.set $assembly/index/data
  call $~lib/staticarray/StaticArray<i32>#constructor
  global.set $assembly/index/cellHeads
  call $~lib/staticarray/StaticArray<i32>#constructor
  global.set $assembly/index/cellNext
  call $~lib/staticarray/StaticArray<i32>#constructor
  global.set $assembly/index/cellStamp
  call $~lib/staticarray/StaticArray<i32>#constructor
  global.set $assembly/index/freeList
 )
 (func $assembly/index/stride (result i32)
  i32.const 10
 )
 (func $assembly/index/step (param $0 f32) (result i32)
  (local $1 i32)
  (local $2 i32)
  (local $3 i32)
  (local $4 f64)
  (local $5 i32)
  (local $6 i32)
  (local $7 i32)
  (local $8 f32)
  (local $9 f32)
  (local $10 f64)
  (local $11 f64)
  (local $12 i32)
  (local $13 i32)
  (local $14 i32)
  (local $15 i32)
  (local $16 i32)
  (local $17 f32)
  (local $18 i32)
  (local $19 i32)
  (local $20 f32)
  (local $21 f32)
  (local $22 f64)
  (local $23 f32)
  (local $24 f64)
  (local $25 f64)
  (local $26 i32)
  loop $for-loop|0
   local.get $1
   global.get $assembly/index/count
   i32.lt_s
   if
    block $for-continue|0
     global.get $assembly/index/data
     local.get $1
     i32.const 10
     i32.mul
     local.tee $3
     i32.const 9
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0
     f32.eq
     br_if $for-continue|0
     local.get $6
     i32.const 1
     i32.add
     local.set $6
     global.get $assembly/index/data
     local.get $3
     i32.const 7
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0
     f32.eq
     br_if $for-continue|0
     global.get $assembly/index/data
     local.get $3
     i32.const 4
     i32.add
     local.tee $7
     global.get $assembly/index/data
     local.get $7
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $0
     f32.const -18
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $3
     global.get $assembly/index/data
     local.get $3
     call $~lib/staticarray/StaticArray<f32>#__get
     global.get $assembly/index/data
     local.get $3
     i32.const 3
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $0
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $3
     i32.const 1
     i32.add
     local.tee $12
     global.get $assembly/index/data
     local.get $12
     call $~lib/staticarray/StaticArray<f32>#__get
     global.get $assembly/index/data
     local.get $7
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $0
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $3
     i32.const 2
     i32.add
     local.tee $13
     global.get $assembly/index/data
     local.get $13
     call $~lib/staticarray/StaticArray<f32>#__get
     global.get $assembly/index/data
     local.get $3
     i32.const 5
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $0
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $3
     i32.const 6
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     local.set $8
     global.get $assembly/index/data
     local.get $12
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $8
     f32.lt
     if
      global.get $assembly/index/data
      local.get $12
      local.get $8
      call $~lib/staticarray/StaticArray<f32>#__set
      global.get $assembly/index/data
      local.get $7
      call $~lib/staticarray/StaticArray<f32>#__get
      f32.const 0
      f32.lt
      if
       global.get $assembly/index/data
       local.get $7
       global.get $assembly/index/data
       local.get $7
       call $~lib/staticarray/StaticArray<f32>#__get
       f32.const -0.3499999940395355
       f32.mul
       call $~lib/staticarray/StaticArray<f32>#__set
      end
      global.get $assembly/index/data
      local.get $3
      i32.const 3
      i32.add
      local.tee $7
      global.get $assembly/index/data
      local.get $7
      call $~lib/staticarray/StaticArray<f32>#__get
      f32.const 0.8799999952316284
      f32.mul
      call $~lib/staticarray/StaticArray<f32>#__set
      global.get $assembly/index/data
      local.get $3
      i32.const 5
      i32.add
      local.tee $7
      global.get $assembly/index/data
      local.get $7
      call $~lib/staticarray/StaticArray<f32>#__get
      f32.const 0.8799999952316284
      f32.mul
      call $~lib/staticarray/StaticArray<f32>#__set
      global.get $assembly/index/data
      local.get $3
      i32.const 4
      i32.add
      local.tee $3
      call $~lib/staticarray/StaticArray<f32>#__get
      f64.promote_f32
      f64.abs
      f64.const 0.4
      f64.lt
      if
       global.get $assembly/index/data
       local.get $3
       f32.const 0
       call $~lib/staticarray/StaticArray<f32>#__set
      end
     end
    end
    local.get $1
    i32.const 1
    i32.add
    local.set $1
    br $for-loop|0
   end
  end
  global.get $assembly/index/stamp
  i32.const 1
  i32.add
  global.set $assembly/index/stamp
  global.get $assembly/index/stamp
  i32.eqz
  if
   i32.const 0
   local.set $1
   loop $for-loop|1
    local.get $1
    i32.const 4096
    i32.lt_s
    if
     global.get $assembly/index/cellStamp
     local.get $1
     i32.const 0
     call $~lib/staticarray/StaticArray<i32>#__set
     local.get $1
     i32.const 1
     i32.add
     local.set $1
     br $for-loop|1
    end
   end
   i32.const 1
   global.set $assembly/index/stamp
  end
  loop $for-loop|2
   local.get $2
   global.get $assembly/index/count
   i32.lt_s
   if
    global.get $assembly/index/data
    local.get $2
    i32.const 10
    i32.mul
    local.tee $1
    i32.const 9
    i32.add
    call $~lib/staticarray/StaticArray<f32>#__get
    f32.const 0
    f32.eq
    if (result i32)
     i32.const 1
    else
     global.get $assembly/index/data
     local.get $1
     i32.const 7
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0
     f32.eq
    end
    i32.eqz
    if
     global.get $assembly/index/data
     local.get $1
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0.4000000059604645
     f32.mul
     f32.floor
     i32.trunc_sat_f32_s
     global.get $assembly/index/data
     local.get $1
     i32.const 2
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0.4000000059604645
     f32.mul
     f32.floor
     i32.trunc_sat_f32_s
     call $assembly/index/hashCell
     i32.const 4095
     i32.and
     local.set $1
     global.get $assembly/index/cellStamp
     local.get $1
     call $~lib/staticarray/StaticArray<i32>#__get
     global.get $assembly/index/stamp
     i32.ne
     if
      global.get $assembly/index/cellStamp
      local.get $1
      global.get $assembly/index/stamp
      call $~lib/staticarray/StaticArray<i32>#__set
      global.get $assembly/index/cellHeads
      local.get $1
      i32.const -1
      call $~lib/staticarray/StaticArray<i32>#__set
     end
     global.get $assembly/index/cellNext
     local.get $2
     global.get $assembly/index/cellHeads
     local.get $1
     call $~lib/staticarray/StaticArray<i32>#__get
     call $~lib/staticarray/StaticArray<i32>#__set
     global.get $assembly/index/cellHeads
     local.get $1
     local.get $2
     call $~lib/staticarray/StaticArray<i32>#__set
    end
    local.get $2
    i32.const 1
    i32.add
    local.set $2
    br $for-loop|2
   end
  end
  loop $for-loop|3
   local.get $5
   global.get $assembly/index/count
   i32.lt_s
   if
    global.get $assembly/index/data
    local.get $5
    i32.const 10
    i32.mul
    local.tee $7
    i32.const 9
    i32.add
    call $~lib/staticarray/StaticArray<f32>#__get
    f32.const 0
    f32.eq
    if (result i32)
     i32.const 1
    else
     global.get $assembly/index/data
     local.get $7
     i32.const 7
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0
     f32.eq
    end
    i32.eqz
    if
     global.get $assembly/index/data
     local.get $7
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0.4000000059604645
     f32.mul
     f32.floor
     i32.trunc_sat_f32_s
     local.set $13
     global.get $assembly/index/data
     local.get $7
     i32.const 2
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     f32.const 0.4000000059604645
     f32.mul
     f32.floor
     i32.trunc_sat_f32_s
     local.set $14
     i32.const -1
     local.set $1
     loop $for-loop|4
      local.get $1
      i32.const 1
      i32.le_s
      if
       i32.const -1
       local.set $3
       loop $for-loop|5
        local.get $3
        i32.const 1
        i32.le_s
        if
         global.get $assembly/index/cellStamp
         local.get $3
         local.get $13
         i32.add
         local.get $1
         local.get $14
         i32.add
         call $assembly/index/hashCell
         i32.const 4095
         i32.and
         local.tee $2
         call $~lib/staticarray/StaticArray<i32>#__get
         global.get $assembly/index/stamp
         i32.eq
         if
          global.get $assembly/index/cellHeads
          local.get $2
          call $~lib/staticarray/StaticArray<i32>#__get
          local.set $2
          loop $while-continue|6
           local.get $2
           i32.const 0
           i32.ge_s
           if
            local.get $2
            local.get $5
            i32.gt_s
            if
             global.get $assembly/index/data
             local.get $2
             i32.const 10
             i32.mul
             local.tee $12
             call $~lib/staticarray/StaticArray<f32>#__get
             global.get $assembly/index/data
             local.get $7
             call $~lib/staticarray/StaticArray<f32>#__get
             f32.sub
             local.tee $8
             local.get $8
             f32.mul
             global.get $assembly/index/data
             local.get $12
             i32.const 1
             i32.add
             local.tee $15
             call $~lib/staticarray/StaticArray<f32>#__get
             global.get $assembly/index/data
             local.get $7
             i32.const 1
             i32.add
             local.tee $16
             call $~lib/staticarray/StaticArray<f32>#__get
             f32.sub
             local.tee $17
             local.get $17
             f32.mul
             f32.add
             global.get $assembly/index/data
             local.get $12
             i32.const 2
             i32.add
             local.tee $18
             call $~lib/staticarray/StaticArray<f32>#__get
             global.get $assembly/index/data
             local.get $7
             i32.const 2
             i32.add
             local.tee $19
             call $~lib/staticarray/StaticArray<f32>#__get
             f32.sub
             local.tee $20
             local.get $20
             f32.mul
             f32.add
             local.tee $9
             f32.const 0
             f32.gt
             local.get $9
             global.get $assembly/index/data
             local.get $7
             i32.const 6
             i32.add
             call $~lib/staticarray/StaticArray<f32>#__get
             global.get $assembly/index/data
             local.get $12
             i32.const 6
             i32.add
             call $~lib/staticarray/StaticArray<f32>#__get
             f32.add
             local.tee $0
             local.get $0
             f32.mul
             f32.lt
             i32.and
             if
              local.get $8
              f64.promote_f32
              f64.const 1
              local.get $9
              f32.sqrt
              local.tee $21
              f64.promote_f32
              f64.div
              local.tee $11
              f64.mul
              local.set $22
              global.get $assembly/index/data
              local.get $7
              i32.const 7
              i32.add
              call $~lib/staticarray/StaticArray<f32>#__get
              local.tee $8
              global.get $assembly/index/data
              local.get $12
              i32.const 7
              i32.add
              call $~lib/staticarray/StaticArray<f32>#__get
              local.tee $9
              f32.add
              local.tee $23
              f32.const 0
              f32.gt
              if
               global.get $assembly/index/data
               local.get $7
               global.get $assembly/index/data
               local.get $7
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $22
               local.get $0
               local.get $21
               f32.sub
               local.get $23
               f32.div
               local.tee $0
               f64.promote_f32
               f64.mul
               local.tee $4
               local.get $8
               f64.promote_f32
               f64.mul
               f64.sub
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $16
               global.get $assembly/index/data
               local.get $16
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $17
               f64.promote_f32
               local.get $11
               f64.mul
               local.tee $10
               local.get $0
               f64.promote_f32
               f64.mul
               local.tee $24
               local.get $8
               f64.promote_f32
               f64.mul
               f64.sub
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $19
               global.get $assembly/index/data
               local.get $19
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $20
               f64.promote_f32
               local.get $11
               f64.mul
               local.tee $11
               local.get $0
               f64.promote_f32
               f64.mul
               local.tee $25
               local.get $8
               f64.promote_f32
               f64.mul
               f64.sub
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $12
               global.get $assembly/index/data
               local.get $12
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $4
               local.get $9
               f64.promote_f32
               f64.mul
               f64.add
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $15
               global.get $assembly/index/data
               local.get $15
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $24
               local.get $9
               f64.promote_f32
               f64.mul
               f64.add
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $18
               global.get $assembly/index/data
               local.get $18
               call $~lib/staticarray/StaticArray<f32>#__get
               f64.promote_f32
               local.get $25
               local.get $9
               f64.promote_f32
               f64.mul
               f64.add
               f32.demote_f64
               call $~lib/staticarray/StaticArray<f32>#__set
               global.get $assembly/index/data
               local.get $12
               i32.const 3
               i32.add
               local.tee $15
               call $~lib/staticarray/StaticArray<f32>#__get
               global.get $assembly/index/data
               local.get $7
               i32.const 3
               i32.add
               local.tee $16
               call $~lib/staticarray/StaticArray<f32>#__get
               f32.sub
               f64.promote_f32
               local.get $22
               f64.mul
               global.get $assembly/index/data
               local.get $12
               i32.const 4
               i32.add
               local.tee $18
               call $~lib/staticarray/StaticArray<f32>#__get
               global.get $assembly/index/data
               local.get $7
               i32.const 4
               i32.add
               local.tee $19
               call $~lib/staticarray/StaticArray<f32>#__get
               f32.sub
               f64.promote_f32
               local.get $10
               f64.mul
               f64.add
               global.get $assembly/index/data
               local.get $12
               i32.const 5
               i32.add
               local.tee $12
               call $~lib/staticarray/StaticArray<f32>#__get
               global.get $assembly/index/data
               local.get $7
               i32.const 5
               i32.add
               local.tee $26
               call $~lib/staticarray/StaticArray<f32>#__get
               f32.sub
               f64.promote_f32
               local.get $11
               f64.mul
               f64.add
               local.tee $4
               f64.const 0
               f64.lt
               if
                global.get $assembly/index/data
                local.get $16
                global.get $assembly/index/data
                local.get $16
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $4
                f64.const -1.3499999940395355
                f64.mul
                local.get $23
                f64.promote_f32
                f64.div
                local.tee $4
                local.get $22
                f64.mul
                local.tee $22
                local.get $8
                f64.promote_f32
                f64.mul
                f64.sub
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
                global.get $assembly/index/data
                local.get $19
                global.get $assembly/index/data
                local.get $19
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $4
                local.get $10
                f64.mul
                local.tee $10
                local.get $8
                f64.promote_f32
                f64.mul
                f64.sub
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
                global.get $assembly/index/data
                local.get $26
                global.get $assembly/index/data
                local.get $26
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $4
                local.get $11
                f64.mul
                local.tee $4
                local.get $8
                f64.promote_f32
                f64.mul
                f64.sub
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
                global.get $assembly/index/data
                local.get $15
                global.get $assembly/index/data
                local.get $15
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $22
                local.get $9
                f64.promote_f32
                f64.mul
                f64.add
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
                global.get $assembly/index/data
                local.get $18
                global.get $assembly/index/data
                local.get $18
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $10
                local.get $9
                f64.promote_f32
                f64.mul
                f64.add
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
                global.get $assembly/index/data
                local.get $12
                global.get $assembly/index/data
                local.get $12
                call $~lib/staticarray/StaticArray<f32>#__get
                f64.promote_f32
                local.get $4
                local.get $9
                f64.promote_f32
                f64.mul
                f64.add
                f32.demote_f64
                call $~lib/staticarray/StaticArray<f32>#__set
               end
              end
             end
            end
            global.get $assembly/index/cellNext
            local.get $2
            call $~lib/staticarray/StaticArray<i32>#__get
            local.set $2
            br $while-continue|6
           end
          end
         end
         local.get $3
         i32.const 1
         i32.add
         local.set $3
         br $for-loop|5
        end
       end
       local.get $1
       i32.const 1
       i32.add
       local.set $1
       br $for-loop|4
      end
     end
    end
    local.get $5
    i32.const 1
    i32.add
    local.set $5
    br $for-loop|3
   end
  end
  local.get $6
 )
 (func $assembly/index/maxBodies (result i32)
  i32.const 4096
 )
 (func $assembly/index/impulse (param $0 i32) (param $1 f32) (param $2 f32) (param $3 f32) (result i32)
  (local $4 i32)
  (local $5 i32)
  (local $6 f32)
  loop $for-loop|0
   local.get $5
   global.get $assembly/index/count
   i32.lt_s
   if
    global.get $assembly/index/data
    local.get $5
    i32.const 10
    i32.mul
    local.tee $4
    i32.const 9
    i32.add
    call $~lib/staticarray/StaticArray<f32>#__get
    f32.const 0
    f32.ne
    if (result i32)
     global.get $assembly/index/data
     local.get $4
     i32.const 8
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     i32.trunc_sat_f32_s
     local.get $0
     i32.eq
    else
     i32.const 0
    end
    if
     global.get $assembly/index/data
     local.get $4
     i32.const 7
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     local.set $6
     global.get $assembly/index/data
     local.get $4
     i32.const 3
     i32.add
     local.tee $0
     global.get $assembly/index/data
     local.get $0
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $1
     local.get $6
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $4
     i32.const 4
     i32.add
     local.tee $0
     global.get $assembly/index/data
     local.get $0
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $2
     local.get $6
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/data
     local.get $4
     i32.const 5
     i32.add
     local.tee $0
     global.get $assembly/index/data
     local.get $0
     call $~lib/staticarray/StaticArray<f32>#__get
     local.get $3
     local.get $6
     f32.mul
     f32.add
     call $~lib/staticarray/StaticArray<f32>#__set
     i32.const 1
     return
    end
    local.get $5
    i32.const 1
    i32.add
    local.set $5
    br $for-loop|0
   end
  end
  i32.const 0
 )
 (func $assembly/index/freeEntity (param $0 i32)
  (local $1 i32)
  (local $2 i32)
  loop $for-loop|0
   local.get $1
   global.get $assembly/index/count
   i32.lt_s
   if
    global.get $assembly/index/data
    local.get $1
    i32.const 10
    i32.mul
    local.tee $2
    i32.const 9
    i32.add
    call $~lib/staticarray/StaticArray<f32>#__get
    f32.const 0
    f32.ne
    if (result i32)
     global.get $assembly/index/data
     local.get $2
     i32.const 8
     i32.add
     call $~lib/staticarray/StaticArray<f32>#__get
     i32.trunc_sat_f32_s
     local.get $0
     i32.eq
    else
     i32.const 0
    end
    if
     global.get $assembly/index/data
     local.get $2
     i32.const 9
     i32.add
     f32.const 0
     call $~lib/staticarray/StaticArray<f32>#__set
     global.get $assembly/index/freeTop
     i32.const 4096
     i32.lt_s
     if
      global.get $assembly/index/freeList
      global.get $assembly/index/freeTop
      local.get $1
      call $~lib/staticarray/StaticArray<i32>#__set
      global.get $assembly/index/freeTop
      i32.const 1
      i32.add
      global.set $assembly/index/freeTop
     end
     return
    end
    local.get $1
    i32.const 1
    i32.add
    local.set $1
    br $for-loop|0
   end
  end
 )
 (func $assembly/index/dataPtr (result i32)
  global.get $assembly/index/data
 )
 (func $assembly/index/clear
  (local $0 i32)
  loop $for-loop|0
   local.get $0
   global.get $assembly/index/data
   i32.const 20
   i32.sub
   i32.load offset=16
   i32.const 2
   i32.shr_u
   i32.lt_s
   if
    global.get $assembly/index/data
    local.get $0
    f32.const 0
    call $~lib/staticarray/StaticArray<f32>#__set
    local.get $0
    i32.const 1
    i32.add
    local.set $0
    br $for-loop|0
   end
  end
  i32.const 0
  global.set $assembly/index/count
  i32.const 0
  global.set $assembly/index/freeTop
 )
 (func $assembly/index/bodyCount (result i32)
  global.get $assembly/index/count
 )
 (func $assembly/index/alloc (param $0 i32) (param $1 f32) (param $2 f32) (param $3 f32) (param $4 f32) (param $5 f32) (result i32)
  (local $6 i32)
  (local $7 i32)
  global.get $assembly/index/freeTop
  i32.const 0
  i32.gt_s
  if
   global.get $assembly/index/freeTop
   i32.const 1
   i32.sub
   global.set $assembly/index/freeTop
   global.get $assembly/index/freeList
   global.get $assembly/index/freeTop
   call $~lib/staticarray/StaticArray<i32>#__get
   local.set $7
  else
   global.get $assembly/index/count
   local.set $7
   global.get $assembly/index/count
   i32.const 1
   i32.add
   global.set $assembly/index/count
  end
  local.get $7
  i32.const 4096
  i32.ge_s
  if
   i32.const -1
   return
  end
  global.get $assembly/index/data
  local.get $7
  i32.const 10
  i32.mul
  local.tee $6
  local.get $1
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 1
  i32.add
  local.get $2
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 2
  i32.add
  local.get $3
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 3
  i32.add
  f32.const 0
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 4
  i32.add
  f32.const 0
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 5
  i32.add
  f32.const 0
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 6
  i32.add
  local.get $4
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 7
  i32.add
  f32.const 1
  local.get $5
  f32.div
  f32.const 0
  local.get $5
  f32.const 0
  f32.gt
  select
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 8
  i32.add
  local.get $0
  f32.convert_i32_s
  call $~lib/staticarray/StaticArray<f32>#__set
  global.get $assembly/index/data
  local.get $6
  i32.const 9
  i32.add
  f32.const 1
  call $~lib/staticarray/StaticArray<f32>#__set
  local.get $7
 )
)
