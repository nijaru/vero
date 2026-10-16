{-# LANGUAGE BangPatterns #-}
module Records
  ( View(..), Buffer, newBuffer, bufferLength, viewBytes, foldView, writeByte, readByte
  , Index, ParseError(..), parse, entries, findValue, recover, readInput
  ) where

import Control.Exception
import Control.Monad (forM_, when)
import Data.Array.IO (IOUArray, getBounds, newArray, readArray, writeArray)
import qualified Data.ByteString as B
import Data.Word
import System.IO

type Buffer = IOUArray Int Word8

data View = View !Buffer !Int !Int

data Index = Index !Buffer !Int ![(Int, Int, Int)]

data ParseError = ParseError !String !Int deriving Show
instance Exception ParseError

newBuffer :: Int -> IO Buffer
newBuffer n = newArray (0, n - 1) 0

bufferLength :: Buffer -> IO Int
bufferLength bytes = getBounds bytes >>= \(start, end) -> pure (end - start + 1)

readByte :: Buffer -> Int -> IO Word8
readByte = readArray

writeByte :: Buffer -> Int -> Word8 -> IO ()
writeByte = writeArray

viewBytes :: View -> IO [Word8]
viewBytes (View bytes start len) = mapM (readArray bytes) [start .. start + len - 1]

-- Streaming observation directly over backing; no payload snapshot for folds.
foldView :: (a -> Word8 -> a) -> a -> View -> IO a
foldView step initial (View bytes start len) = go start initial
  where
    go !i !acc
      | i == start + len = pure acc
      | otherwise = readArray bytes i >>= \b -> go (i + 1) (step acc b)

keyByte :: Word8 -> Bool
keyByte b = (b >= 65 && b <= 90) || (b >= 97 && b <= 122)
         || (b >= 48 && b <= 57) || b == 95

parse :: Buffer -> Int -> IO Index
parse bytes size = go 0 0 (-1) []
  where
    go !i !start !eq !rows
      | i == size = if start == size
          then pure (Index bytes size (reverse rows))
          else throwIO (ParseError "missing newline" size)
      | otherwise = do
          b <- readArray bytes i
          if b == 10 then
            if eq < 0 then throwIO (ParseError "missing equals" start)
            else go (i + 1) (i + 1) (-1) ((start, eq, i) : rows)
          else if eq < 0 then
            if b == 61 && i > start then go (i + 1) start i rows
            else if keyByte b then go (i + 1) start eq rows
            else throwIO (ParseError "invalid byte" i)
          else if b < 32 || b > 126 then throwIO (ParseError "invalid byte" i)
          else go (i + 1) start eq rows

entries :: Index -> [(View, View)]
entries (Index bytes _ rows) =
  [(View bytes s (e - s), View bytes (e + 1) (n - e - 1)) | (s, e, n) <- rows]

equalsText :: View -> String -> IO Bool
equalsText (View bytes start len) = go start
  where
    go !i [] = pure (i == start + len)
    go !i (c:cs)
      | i == start + len = pure False
      | otherwise = do
          b <- readArray bytes i
          if toEnum (fromIntegral b) == c then go (i + 1) cs else pure False

findValue :: Index -> String -> IO (Maybe View)
findValue index key = go (entries index)
  where
    go [] = pure Nothing
    go ((k, v) : rest) = do
      matches <- equalsText k key
      if matches then pure (Just v) else go rest

-- This is a protocol transfer, not static invalidation of aliases to Index/View.
recover :: Index -> (Buffer, Int)
recover (Index bytes size _) = (bytes, size)

-- At most limit+1 bytes are read. The strict ByteString is staging storage;
-- the index itself retains one mutable array and spans, not per-record copies.
readInput :: FilePath -> IO (Buffer, Int)
readInput path = withBinaryFile path ReadMode $ \h -> do
  bytes <- B.hGet h (1048576 + 1)
  when (B.length bytes > 1048576) (ioError (userError "too large"))
  array <- newBuffer (B.length bytes)
  forM_ [0 .. B.length bytes - 1] $ \i -> writeArray array i (B.index bytes i)
  pure (array, B.length bytes)
