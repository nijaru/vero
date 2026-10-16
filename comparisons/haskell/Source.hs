{-# LANGUAGE BangPatterns #-}
module Source
  ( Pool, Lease, newPool, checkout, getLease, release, sameLease, closePool
  , poolCounts, withLease, Fault(..), Record(..), Message(..), Frame
  , Source(..), Framed(..), framed, nextSelected
  , Refused(..), Store, newStore, insert, stored
  ) where

import Control.Exception
import Control.Monad (forM_, when)
import qualified Data.ByteString as B
import Data.IORef
import Data.Word
import Records

-- The IORef is the authoritative single-slot state, including while checked out.
data Pool a = Pool !(IORef (Maybe a)) !(IORef Bool) !(IORef Int) !(IORef Int)
data Lease a = Lease !(Pool a) !(IORef (Maybe a))

newPool :: a -> IO (Pool a)
newPool value = Pool <$> newIORef (Just value) <*> newIORef False
                     <*> newIORef 0 <*> newIORef 0

checkout :: Pool a -> IO (Lease a)
checkout pool@(Pool slot closed outs _) = do
  dead <- readIORef closed
  item <- readIORef slot
  case (dead, item) of
    (False, Just value) -> do
      writeIORef slot Nothing
      modifyIORef' outs (+ 1)
      Lease pool <$> newIORef (Just value)
    _ -> throwIO (Fault "NoBuffer")

getLease :: Lease a -> IO a
getLease (Lease _ live) = readIORef live >>= maybe
  (throwIO (Fault "released lease")) pure

release :: Lease a -> IO ()
release lease@(Lease (Pool slot _ _ returns) live) = do
  item <- getLease lease
  writeIORef slot (Just item)
  writeIORef live Nothing
  modifyIORef' returns (+ 1)

sameLease :: Lease a -> Lease a -> Bool
sameLease (Lease _ a) (Lease _ b) = a == b

closePool :: Pool a -> IO ()
closePool (Pool slot closed _ _) = do
  available <- readIORef slot
  dead <- readIORef closed
  case available of
    Just _ | not dead -> writeIORef slot Nothing >> writeIORef closed True
    _ -> throwIO (Fault "pool not free")

poolCounts :: Pool a -> IO (Int, Int)
poolCounts (Pool _ _ outs returns) = (,) <$> readIORef outs <*> readIORef returns

withLease :: Pool a -> (Lease a -> IO b) -> IO b
withLease pool = bracket (checkout pool) release

data Fault = Fault String deriving (Show, Eq)
instance Exception Fault

data Record = Record { kind :: !Word8, value :: !Word8, payload :: !View }

class Message a where
  decode :: a -> IO Record
  releaseItem :: a -> IO ()

data Frame = Frame !(Lease Buffer) !Int
instance Message Frame where
  decode (Frame lease len) = do
    when (len /= 2) (throwIO (Fault "WrongLength"))
    buffer <- getLease lease
    Record <$> readByte buffer 0 <*> readByte buffer 1 <*> pure (View buffer 0 len)
  releaseItem (Frame lease _) = release lease

-- A source can return its selected item; the dynamic lease remains occupied
-- until releaseItem. Haskell does not statically prevent keeping a stale View.
newtype Source a = Source { next :: IO (Maybe a) }
data Framed = Framed { source :: !(Source Frame), cursor :: !(IORef Int), frames :: !(IORef Int) }

framed :: B.ByteString -> Pool Buffer -> IO Framed
framed input pool = do
  pos <- newIORef 0
  count <- newIORef 0
  let step = do
        i <- readIORef pos
        if i == B.length input then pure Nothing else do
          let !len = fromIntegral (B.index input i)
          writeIORef pos (i + 1)
          -- onException releases early read failures, but successful return
          -- transfers the exact lease to the caller.
          lease <- checkout pool
          (do
            buffer <- getLease lease
            capacity <- bufferLength buffer
            when (len > capacity) (throwIO (Fault "TooLong"))
            when (len > B.length input - i - 1) (throwIO (Fault "Truncated"))
            forM_ [0 .. len - 1] $ \j -> writeByte buffer j (B.index input (i + 1 + j))
            writeIORef pos (i + 1 + len)
            modifyIORef' count (+ 1)
            pure (Just (Frame lease len))) `onException` release lease
  pure (Framed (Source step) pos count)

nextSelected :: Message a => Source a -> (Record -> IO Bool) -> IO (Maybe a)
nextSelected src select = do
  item <- next src
  case item of
    Nothing -> pure Nothing
    Just frame -> do
      keep <- (decode frame >>= select) `onException` releaseItem frame
      if keep then pure (Just frame)
      else releaseItem frame >> nextSelected src select

-- Refusal carries the actual a, including when a is a resource-bearing lease.
data Refused a = Refused { refused :: a, cause :: String }
data Store a = Store !Int !(IORef [a]) !(IORef Int)

newStore :: Int -> IO (Store a)
newStore limit = Store limit <$> newIORef [] <*> newIORef 0

insert :: Store a -> a -> IO (Either (Refused a) ())
insert (Store limit items count) item = do
  n <- readIORef count
  if n >= limit then pure (Left (Refused item "Policy")) else do
    modifyIORef' items (item :)
    writeIORef count (n + 1)
    pure (Right ())

stored :: Store a -> IO [a]
stored (Store _ items _) = reverse <$> readIORef items
